"""Build the Windows installer from distribution/nsis/template.nsi with NSIS itself.

The release candidates ship the CPUI app (native/app) from 0.9.0-beta.1. It is not a Tauri app,
so `tauri bundle` cannot make its installer. The installer carries no app either: it downloads
ASTAROT.zip from the release it came from and installs that (Section Install). This tool fills in
the template's fields with the values tauri-bundler gives them, and runs makensis on the result:

- the same NSIS release and nsis_tauri_utils plugin as the original installer, pinned by
  size and SHA-256 in tools/nsis/nsis-tools.json;
- the Tauri bundler's messages for the installer's two languages, in tools/nsis/languages/;
- the script, the language files and the license at target/<profile>/nsis/x64/, where Tauri
  writes them, so that the template's relative paths reach distribution/nsis/ as they do there.

What differs from a Tauri bundle: the WebView2 section installs nothing (`skip`), because the
CPUI app draws its windows itself; and the messages carry the product name where the Tauri
bundler leaves its placeholder.

    python tools/nsis_installer.py --binary build/windows/package/astarot.exe \
        --resources build/windows/_internal --output ASTAROT_<version>_x64-setup.exe --download-tools

On Linux, --wine runs the pinned makensis.exe with Wine (the script then names its files as
Wine sees them, under Z:), and --render-only writes the script without building it.
"""
import argparse
import hashlib
import json
import tomllib
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.request import Request, urlopen
import zipfile

try:
    from .download_retry import retrying
except ImportError:
    from download_retry import retrying

ROOT = Path(__file__).resolve().parents[1]
TEMPLATE = ROOT / 'distribution/nsis/template.nsi'
CONFIG = ROOT / 'distribution/product.json'
TOOLS = ROOT / 'tools/nsis/nsis-tools.json'
LANGUAGES = ROOT / 'tools/nsis/languages'
# Tauri's own name for the installer it builds, renamed to --output afterwards.
OUT_FILE = 'nsis-output.exe'
# The CPUI app draws its windows itself and needs no WebView2 runtime. Any value other than the
# template's three install modes skips the section (the value tauri-bundler gives `skip`).
WEBVIEW2_MODE = 'skip'
BOM = '﻿'
# {{name}}, {{this}} or {{this.[1]}}, with the backslashes in front of it: handlebars reads `\\{{`
# as one backslash and then the field, and `\{{` as the text `{{`.
FIELD = re.compile(r'(\\*)\{\{([^{}#/]+)\}\}')
EACH = re.compile(r'\{\{#each ([A-Za-z_][A-Za-z0-9_]*)\}\}(.*?)\{\{/each\}\}', re.S)
# A block tag alone on its line takes the line with it, the indent and the line break included
# (handlebars' "standalone" tags).
STANDALONE = re.compile(r'^[ \t]*(\{\{[#/][^{}]*\}\})[ \t]*(?:\r?\n|\Z)', re.M)
TAG = re.compile(r'(\\*)\{\{([^{}]*)\}\}')
SUPPORTED = re.compile(r'#each [A-Za-z_][A-Za-z0-9_]*|/each|this|this\.\[\d+\]|[A-Za-z_][A-Za-z0-9_]*')


def _value(data, name, item=None):
    name = name.strip()
    if name == 'this' or name.startswith('this.'):
        if item is None:
            raise ValueError(f'{{{{{name}}}}} outside an each block')
        if name == 'this':
            value = item
        else:
            index = re.fullmatch(r'this\.\[(\d+)\]', name)
            if not index:
                raise ValueError(f'unsupported field {{{{{name}}}}}')
            value = item[int(index.group(1))]
    elif name in data:
        value = data[name]
    else:
        raise ValueError(f'the template asks for {{{{{name}}}}}, which has no value')
    if isinstance(value, bool):
        return 'true' if value else 'false'
    if isinstance(value, (list, tuple, dict)):
        raise ValueError(f'{{{{{name}}}}} is not text')
    return str(value)


def _fields(text, data, item=None):
    def replace(match):
        slashes, name = match.group(1), match.group(2)
        if len(slashes) % 2:
            # `\{{…}}` is the text itself, without the backslash.
            return slashes[:-1].replace('\\\\', '\\') + match.group(0)[len(slashes):]
        return slashes[:len(slashes) // 2] + _value(data, name, item)
    return FIELD.sub(replace, text)


def _check_tags(text):
    """Refuses a tag this renderer does not know, and braces that open no tag."""
    for match in TAG.finditer(text):
        if len(match.group(1)) % 2 == 0 and not SUPPORTED.fullmatch(match.group(2).strip()):
            raise ValueError(f'unsupported template tag: {match.group(0).lstrip(chr(92))!r}')
    if '{{' in TAG.sub('', text):
        raise ValueError('"{{" that opens no tag in the template')


def render(text, data):
    """The template with its fields filled in, as handlebars without HTML escaping does it.

    Only what distribution/nsis/template.nsi uses: fields, `{{this}}` and `{{this.[N]}}` inside
    `{{#each list}}…{{/each}}` (not nested). Any other tag, or a field without a value, stops the
    build, so a template that asks for something new cannot build an installer with a gap in it."""
    _check_tags(text)
    def expand(match):
        name, body = match.group(1), match.group(2)
        if '{{#each' in body:
            raise ValueError('nested each blocks are not supported')
        items = data.get(name)
        if not isinstance(items, list):
            raise ValueError(f'{{{{#each {name}}}}} needs a list')
        return ''.join(_fields(body, data, item) for item in items)
    return _fields(EACH.sub(expand, STANDALONE.sub(r'\1', text)), data)


def resources(folder, *, prefix='_internal'):
    """([source, name in the install folder], …) for every file under `folder`, in the order
    tauri-bundler lists them, and the folders to remove after them, the deepest first."""
    folder = Path(folder)
    files = sorted((path for path in folder.rglob('*') if path.is_file()),
                   key=lambda path: path.relative_to(folder).parts)
    if not files:
        raise ValueError(f'no files to install in {folder}')
    rows = [[str(path), '\\'.join((prefix, *path.relative_to(folder).parts))] for path in files]
    ancestors = set()
    for _, name in rows:
        parent = PurePosixPath(*name.split('\\')).parent
        ancestors.update(part for part in (parent, *parent.parents) if str(part) != '.')
    ordered = sorted(ancestors, key=lambda part: part.parts)
    ordered.sort(key=lambda part: len(part.parts), reverse=True)
    return rows, ['\\'.join(part.parts) for part in ordered]


def version_with_build(version):
    """Windows' four-number version: X.Y.Z.0, or X.Y.Z.<build> for a numeric +build."""
    match = re.fullmatch(r'(\d+)\.(\d+)\.(\d+)(?:-[0-9A-Za-z.-]+)?(?:\+([0-9A-Za-z.-]+))?', version)
    if not match:
        raise ValueError(f'not a version: {version}')
    build = match.group(4) if match.group(4) and match.group(4).isdigit() else '0'
    return '.'.join((*match.groups()[:3], build))


def wine_path(path):
    """`path` as a Windows program under Wine reads it: the root of the file system is Z:."""
    return 'Z:' + str(Path(path).resolve()).replace('/', '\\')


def product_config():
    config = json.loads(CONFIG.read_text(encoding='utf-8'))
    config['version'] = tomllib.loads((ROOT / "native/app/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    return config


def template_data(*, binary, rows, ancestors, language_files, plugins, license_file, config=None,
                  host_path=str):
    """The template's fields, as tauri-bundler fills them for distribution/product.json.
    `host_path` writes a path the way makensis reads it."""
    config = product_config() if config is None else config
    bundle = config['bundle']
    nsis = bundle['windows']['nsis']
    size = Path(binary).stat().st_size + sum(Path(source).stat().st_size for source, _ in rows)
    return {
        'arch': 'x64',
        'bundle_id': config['identifier'],
        'manufacturer': bundle['publisher'],
        'product_name': config['productName'],
        'short_description': bundle.get('shortDescription', ''),
        'copyright': bundle['copyright'],
        'version': config['version'],
        'version_with_build': version_with_build(config['version']),
        'file_description': '',
        'compression': 'lzma',
        'install_mode': nsis.get('installMode', 'currentUser'),
        'allow_downgrades': True,
        'display_language_selector': bool(nsis.get('displayLanguageSelector', False)),
        'languages': list(nsis.get('languages', ['English'])),
        'language_files': [host_path(path) for path in language_files],
        'license': host_path(license_file),
        'installer_icon': '',
        'header_image': '',
        'sidebar_image': '',
        'main_binary_name': config['mainBinaryName'],
        'main_binary_path': host_path(Path(binary).resolve()),
        'out_file': OUT_FILE,
        'resources': rows,
        'resources_ancestors': ancestors,
        'binaries': [],
        # Kibibytes, as tauri-bundler counts them for the Apps list.
        'estimated_size': str(size // 1024),
        'additional_plugins_path': host_path(plugins),
        'install_webview2_mode': WEBVIEW2_MODE,
        'webview2_installer_args': '/silent',
        'webview2_bootstrapper_path': '',
        'webview2_installer_path': '',
        'uninstaller_sign_cmd': '',
    }


def _digest(path):
    hasher = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1 << 20), b''):
            hasher.update(block)
    return hasher.hexdigest()


def _fetch(row, target):
    request = Request(row['url'], headers={'User-Agent': 'ASTAROT-installer-build'})

    def attempt():
        with urlopen(request, timeout=60) as response:
            return response.read(row['size'] + 1)

    data = retrying(attempt, row['name'])
    if len(data) != row['size'] or hashlib.sha256(data).hexdigest() != row['sha256']:
        raise ValueError(f'{row["name"]}: the download does not match its pin')
    with tempfile.NamedTemporaryFile(dir=target.parent, delete=False) as output:
        output.write(data)
    Path(output.name).replace(target)


def _pinned(directory, row, download):
    target = directory / row['name']
    if not target.is_file() and download:
        _fetch(row, target)
    if not target.is_file() or target.stat().st_size != row['size'] or _digest(target) != row['sha256']:
        raise ValueError(f'{target} is missing or does not match its pin (--download-tools fetches it)')
    return target


def _extract(archive, folder, destination):
    """Unpacks `folder/` of the pinned archive into `destination`, refusing any other path."""
    with zipfile.ZipFile(archive) as source:
        for member in source.infolist():
            path = PurePosixPath(member.filename)
            if path.is_absolute() or '..' in path.parts or path.parts[:1] != (folder,):
                raise ValueError(f'unexpected path in {archive.name}: {member.filename}')
        with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
            source.extractall(temporary)
            if destination.exists():
                shutil.rmtree(destination)
            Path(temporary, folder).rename(destination)


def toolset(directory, *, download=False):
    """(makensis.exe, the folder of the extra plugin) from the pinned downloads in `directory`."""
    directory = Path(directory)
    if directory.is_symlink():
        raise ValueError('the tool folder must not be a symlink')
    directory.mkdir(parents=True, exist_ok=True)
    pins = json.loads(TOOLS.read_text(encoding='utf-8'))
    archive = _pinned(directory, pins['nsis'], download)
    nsis = directory / pins['nsis']['folder']
    marker = nsis / '.unpacked-from'
    if not marker.is_file() or marker.read_text(encoding='ascii').strip() != pins['nsis']['sha256']:
        _extract(archive, pins['nsis']['folder'], nsis)
        marker.write_text(pins['nsis']['sha256'] + '\n', encoding='ascii')
    plugin = _pinned(directory, pins['plugin'], download)
    plugins = directory / 'plugins/x86-unicode'
    plugins.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(plugin, plugins / plugin.name)
    makensis = nsis / 'makensis.exe'
    if not makensis.is_file():
        raise ValueError(f'{makensis} is missing from the NSIS archive')
    return makensis, plugins


def _write(path, text):
    # UTF-8 with a byte order mark, as tauri-bundler writes the script, the license and the
    # language files; makensis is told the same with -INPUTCHARSET.
    path.write_text(text if text.startswith(BOM) else BOM + text, encoding='utf-8', newline='\n')


def write_script(work, *, binary, resources_folder, plugins, config=None, host_path=str):
    """Writes installer.nsi, the language files and the license into `work`; returns the script."""
    work = Path(work)
    work.mkdir(parents=True, exist_ok=True)
    config = product_config() if config is None else config
    license_file = work / 'license_file'
    _write(license_file, (ROOT / 'LICENSE').read_text(encoding='utf-8'))
    rows, ancestors = resources(resources_folder)
    names = list(config['bundle']['windows']['nsis'].get('languages', ['English']))
    language_files = [work / f'{name}.nsh' for name in names]
    data = template_data(binary=binary, rows=rows, ancestors=ancestors, language_files=language_files,
                         plugins=plugins, license_file=license_file, config=config, host_path=host_path)
    for name, path in zip(names, language_files):
        source = LANGUAGES / f'{name}.nsh'
        if not source.is_file():
            raise ValueError(f'no messages for the installer language {name} in {LANGUAGES}')
        _write(path, render(source.read_text(encoding='utf-8'), data))
    script = work / 'installer.nsi'
    _write(script, render(TEMPLATE.read_text(encoding='utf-8'), data))
    return script


def build(script, output, makensis):
    """Runs makensis on `script` and moves the installer it writes to `output`."""
    script = Path(script)
    (script.parent / OUT_FILE).unlink(missing_ok=True)
    env = {key: value for key, value in os.environ.items() if key not in ('NSISDIR', 'NSISCONFDIR')}
    command = [*makensis, '-INPUTCHARSET', 'UTF8', '-OUTPUTCHARSET', 'UTF8', '-V3', script.name]
    print('+ ' + ' '.join(map(str, command)), flush=True)
    subprocess.run(list(map(str, command)), cwd=script.parent, env=env, check=True)
    output = Path(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(script.parent / OUT_FILE, output)
    return output


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n', 1)[0])
    parser.add_argument('--binary', type=Path, required=True, help="the app's executable, as the package carries it")
    parser.add_argument('--resources', type=Path, required=True, help='the _internal folder the package carries')
    parser.add_argument('--output', type=Path, help='the installer to write (not with --render-only)')
    parser.add_argument('--profile', choices=('release', 'debug'), default='release',
                        help='the target folder to write the script in, as Tauri does')
    parser.add_argument('--tools-dir', type=Path, default=ROOT / 'build/nsis-tools')
    parser.add_argument('--download-tools', action='store_true', help='fetch the pinned NSIS and plugin')
    parser.add_argument('--wine', action='store_true', help='run the pinned makensis.exe with Wine')
    parser.add_argument('--render-only', action='store_true', help='write the script and stop')
    args = parser.parse_args(argv)
    if not args.render_only and args.output is None:
        parser.error('--output is required unless --render-only')
    if not args.binary.is_file():
        parser.error(f'no executable at {args.binary}')
    if not (args.wine or args.render_only or sys.platform == 'win32'):
        parser.error('makensis.exe runs on Windows; pass --wine or --render-only')
    makensis, plugins = toolset(args.tools_dir, download=args.download_tools)
    work = ROOT / 'target' / args.profile / 'nsis' / 'x64'
    script = write_script(work, binary=args.binary, resources_folder=args.resources, plugins=plugins.resolve(),
                          host_path=wine_path if args.wine else str)
    if args.render_only:
        print(f'Installer script: {script}')
        return
    # build() runs it from the work folder: a --tools-dir given as a relative path must not be
    # read from there. absolute() keeps toolset()'s refusal of a linked folder as it is.
    makensis = makensis.absolute()
    output = build(script, args.output, ['wine', makensis] if args.wine else [makensis])
    print(f'Installer: {output.resolve()} ({output.stat().st_size} bytes, sha256 {_digest(output)})')


if __name__ == '__main__':
    main()
