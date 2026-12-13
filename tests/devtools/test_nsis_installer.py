"""tools/nsis_installer.py fills in the installer's template as the Tauri bundler does, and
tools/build_windows.py packs the CPUI app as the installer expects. Nothing is downloaded and
makensis does not run here; release.yml builds the installer on Windows."""
import hashlib
import json
from pathlib import Path
import re
import sys
import tempfile
import types
import unittest
from unittest.mock import patch
import zipfile

from tools import build_windows
from tools import nsis_installer as ni

ROOT = Path(__file__).resolve().parents[2]


class RenderTest(unittest.TestCase):
    def test_fields_lists_and_backslashes_are_read_as_handlebars_reads_them(self):
        template = ('A "{{name}}"\n'
                    '  {{#each rows}}\n'
                    '    Delete "$INSTDIR\\\\{{this.[1]}}"\n'
                    '  {{/each}}\n'
                    '{{#each names}}\n'
                    '!insertmacro L "{{this}}"\n'
                    '{{/each}}\n'
                    'left \\{{name}}\n')
        data = {'name': 'ASTAROT', 'rows': [['/src/a', '_internal\\a.txt'], ['/src/b', '_internal\\b\\c.bin']],
                'names': ['English', 'Japanese']}
        self.assertEqual(ni.render(template, data),
                         'A "ASTAROT"\n'
                         '    Delete "$INSTDIR\\_internal\\a.txt"\n'
                         '    Delete "$INSTDIR\\_internal\\b\\c.bin"\n'
                         '!insertmacro L "English"\n'
                         '!insertmacro L "Japanese"\n'
                         'left {{name}}\n')

    def test_true_and_false_are_written_as_the_template_compares_them(self):
        self.assertEqual(ni.render('{{a}} {{b}}', {'a': True, 'b': False}), 'true false')

    def test_a_field_without_a_value_stops_the_build(self):
        with self.assertRaisesRegex(ValueError, 'no value'):
            ni.render('{{missing}}', {})
        with self.assertRaisesRegex(ValueError, 'needs a list'):
            ni.render('{{#each rows}}x{{/each}}', {'rows': 'text'})
        with self.assertRaisesRegex(ValueError, 'unsupported'):
            ni.render('{{#if thing}}x{{/if}}', {})
        with self.assertRaisesRegex(ValueError, 'opens no tag'):
            ni.render('{{name', {'name': 'x'})
        with self.assertRaisesRegex(ValueError, 'outside an each'):
            ni.render('{{this}}', {})

    def test_the_installers_version_has_four_numbers(self):
        self.assertEqual(ni.version_with_build('0.9.0-beta.1'), '0.9.0.0')
        self.assertEqual(ni.version_with_build('1.2.3'), '1.2.3.0')
        self.assertEqual(ni.version_with_build('1.2.3+7'), '1.2.3.7')
        with self.assertRaises(ValueError):
            ni.version_with_build('1.2')


class ResourcesTest(unittest.TestCase):
    def test_files_and_their_folders_come_in_the_bundlers_order(self):
        # What tauri-bundler 2.12.6 wrote for these files (the uninstaller's Delete and RMDir lines).
        with tempfile.TemporaryDirectory() as tmp:
            internal = Path(tmp, '_internal')
            for name in ('top.txt', 'build/speechcpp/speech.exe', 'build/aa.txt'):
                Path(internal, name).parent.mkdir(parents=True, exist_ok=True)
                Path(internal, name).write_text(name)
            rows, ancestors = ni.resources(internal)
        self.assertEqual([name for _, name in rows],
                         ['_internal\\build\\aa.txt', '_internal\\build\\speechcpp\\speech.exe', '_internal\\top.txt'])
        self.assertEqual(ancestors, ['_internal\\build\\speechcpp', '_internal\\build', '_internal'])

    def test_an_empty_folder_installs_nothing_and_stops_the_build(self):
        with tempfile.TemporaryDirectory() as tmp, self.assertRaisesRegex(ValueError, 'no files'):
            ni.resources(tmp)


class ScriptTest(unittest.TestCase):
    def write(self, tmp, host_path=str):
        binary = Path(tmp, 'astarot.exe')
        binary.write_bytes(b'x' * 3000)
        internal = Path(tmp, '_internal')
        (internal / 'build/speechcpp').mkdir(parents=True)
        (internal / 'build/speechcpp/speech.exe').write_bytes(b'y' * 2000)
        (internal / 'top.txt').write_text('top')
        work = Path(tmp, 'work')
        script = ni.write_script(work, binary=binary, resources_folder=internal, plugins=Path(tmp, 'plugins'),
                                 host_path=host_path)
        return work, script

    def test_the_real_template_renders_with_the_cpui_apps_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            work, script = self.write(tmp)
            raw = script.read_bytes()
            text = raw.decode('utf-8')
            english = (work / 'English.nsh').read_text(encoding='utf-8')
            japanese = (work / 'Japanese.nsh').read_text(encoding='utf-8')
            license_text = (work / 'license_file').read_text(encoding='utf-8')
        config = json.loads((ROOT / 'package.json').read_text(encoding='utf-8'))
        # UTF-8 with a byte order mark and LF, as tauri-bundler writes it.
        self.assertTrue(raw.startswith(b'\xef\xbb\xbf') and b'\r\n' not in raw)
        self.assertNotIn('{{', text)
        self.assertIn(f'!define VERSION "{config["version"]}"', text)
        self.assertIn('!define MAINBINARYNAME "astarot"', text)
        self.assertIn('!define BUNDLEID "io.github.kein5.astarot"', text)
        # The CPUI app draws its windows itself: the installer installs no WebView2.
        self.assertIn('!define INSTALLWEBVIEW2MODE "skip"', text)
        self.assertIn('!define ESTIMATEDSIZE "4"', text)  # (3000 + 2000 + 3) // 1024
        self.assertIn('    Delete "$INSTDIR\\_internal\\build\\speechcpp\\speech.exe"\n', text)
        self.assertIn('  RMDir /REBOOTOK "$INSTDIR\\_internal\\build\\speechcpp"\n', text)
        self.assertIn('!insertmacro MUI_LANGUAGE "Japanese"\n', text)
        self.assertIn(f'!include "{work / "Japanese.nsh"}"', text)
        # The bundler leaves its placeholder in these messages; this build fills it in.
        self.assertIn('"ASTAROT is running! Please close it first then try again."', english)
        self.assertIn('"ASTAROT は動作中です。', japanese)
        self.assertNotIn('{{', english + japanese)
        self.assertTrue(license_text.startswith('\ufeff'))

    def test_under_wine_the_script_names_its_files_on_drive_z(self):
        with tempfile.TemporaryDirectory() as tmp:
            work, script = self.write(tmp, host_path=ni.wine_path)
            text = script.read_text(encoding='utf-8')
        expected = 'Z:' + str((work / 'license_file').resolve()).replace('/', '\\')
        self.assertIn(f'!define LICENSE "{expected}"', text)

    def test_the_script_sits_where_the_templates_relative_paths_reach_distribution(self):
        # The template's "..\..\..\..\distribution\nsis\" paths (tests/devtools/test_cargo_workspace.py).
        with tempfile.TemporaryDirectory() as tmp, patch.object(ni, 'toolset', return_value=(None, Path(tmp))), \
                patch.object(ni, 'write_script', return_value=Path(tmp, 'installer.nsi')) as write:
            binary = Path(tmp, 'astarot.exe')
            binary.write_bytes(b'x')
            ni.main(['--binary', str(binary), '--resources', tmp, '--render-only'])
        self.assertEqual(write.call_args.args[0], ROOT / 'target/release/nsis/x64')

    def test_makensis_from_a_relative_tools_folder_is_found_from_the_work_folder(self):
        # build() runs makensis with the work folder as its current directory.
        relative = Path('build/nsis-tools/makensis.exe')
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(ni, 'toolset', return_value=(relative, Path(tmp))), \
                patch.object(ni, 'write_script', return_value=Path(tmp, 'installer.nsi')), \
                patch.object(ni, 'build', return_value=Path(tmp, 'setup.exe')) as build:
            Path(tmp, 'setup.exe').write_bytes(b'x')
            binary = Path(tmp, 'astarot.exe')
            binary.write_bytes(b'x')
            ni.main(['--binary', str(binary), '--resources', tmp, '--output', str(Path(tmp, 'setup.exe')),
                     '--tools-dir', 'build/nsis-tools', '--wine'])
        self.assertEqual(build.call_args.args[2], ['wine', relative.absolute()])


class MessagesTest(unittest.TestCase):
    def test_every_message_the_template_shows_is_defined_in_both_languages(self):
        template = ni.TEMPLATE.read_text(encoding='utf-8')
        own = set(re.findall(r'LangString\s+(\w+)', template))
        languages = json.loads(ni.CONFIG.read_text(encoding='utf-8'))['bundle']['windows']['nsis']['languages']
        defined = {name: set(re.findall(r'^LangString\s+(\w+)', (ni.LANGUAGES / f'{name}.nsh').read_text(encoding='utf-8'),
                                        re.MULTILINE)) for name in languages}
        self.assertEqual(defined['English'], defined['Japanese'])
        for name in sorted(set(re.findall(r'\$\((\w+)\)', template))):
            with self.subTest(message=name):
                self.assertIn(name, own | defined['English'])


class ToolsTest(unittest.TestCase):
    def test_the_pins_follow_the_tauri_cli_in_package_json(self):
        pins = json.loads(ni.TOOLS.read_text(encoding='utf-8'))
        package = json.loads((ROOT / 'package.json').read_text(encoding='utf-8'))
        cli = package['devDependencies']['@tauri-apps/cli'].lstrip('^~=')
        # A new Tauri CLI may download another NSIS: compare its pins before changing this one.
        self.assertEqual(pins['tauri_cli'], cli)
        for row in (pins['nsis'], pins['plugin']):
            self.assertTrue(row['url'].startswith('https://github.com/tauri-apps/'), row['url'])
            self.assertRegex(row['sha256'], r'^[0-9a-f]{64}$')
            self.assertGreater(row['size'], 0)
        for name in ('English', 'Japanese'):
            self.assertIn(f'@tauri-apps/cli {cli}', (ni.LANGUAGES / f'{name}.nsh').read_text(encoding='utf-8'))

    def test_a_download_that_does_not_match_its_pin_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, 'tool.zip').write_bytes(b'not the pinned file')
            row = {'name': 'tool.zip', 'size': 19, 'sha256': '0' * 64}
            with self.assertRaisesRegex(ValueError, 'does not match'):
                ni._pinned(Path(tmp), row, False)
            row['sha256'] = hashlib.sha256(b'not the pinned file').hexdigest()
            self.assertEqual(ni._pinned(Path(tmp), row, False), Path(tmp, 'tool.zip'))

    def test_the_archive_unpacks_only_its_own_folder(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp, 'nsis.zip')
            with zipfile.ZipFile(archive, 'w') as output:
                output.writestr('nsis-3.13/makensis.exe', 'exe')
                output.writestr('nsis-3.13/../../escape.txt', 'no')
            with self.assertRaisesRegex(ValueError, 'unexpected path'):
                ni._extract(archive, 'nsis-3.13', Path(tmp, 'out'))
            self.assertFalse(Path(tmp, 'escape.txt').exists())


class WindowsPackageTest(unittest.TestCase):
    def test_the_cpui_executable_is_read_from_cargos_messages(self):
        messages = '\n'.join(json.dumps(row) for row in (
            {'reason': 'compiler-artifact', 'target': {'name': 'astarot-core'}, 'executable': None},
            {'reason': 'compiler-artifact', 'target': {'name': 'astarot-app'}, 'executable': 'C:/t/release/astarot-app.exe'},
            {'reason': 'build-finished', 'success': True}))
        self.assertEqual(build_windows.executable_from(messages), Path('C:/t/release/astarot-app.exe'))
        with self.assertRaises(ValueError):
            build_windows.executable_from('')

    def test_the_package_carries_the_cpui_app_as_astarot_exe_beside_its_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            executable = Path(tmp, 'release/astarot-app.exe')
            executable.parent.mkdir()
            executable.write_bytes(b'MZ cpui')
            internal = Path(tmp, '_internal')
            (internal / 'fonts').mkdir(parents=True)
            (internal / 'fonts/NotoSansJP[wght].ttf').write_bytes(b'font')
            output = Path(tmp, 'ASTAROT.zip')
            # tools/zip.py's progress bar, which the developer CLI tests' Python may lack.
            tqdm_stub = types.ModuleType('tqdm')
            tqdm_stub.tqdm = lambda iterable, **_: iterable
            with patch.dict(sys.modules, {'tqdm': sys.modules.get('tqdm', tqdm_stub)}), \
                    patch.object(build_windows, 'PACKAGE_DIR', Path(tmp, 'package')):
                staged = build_windows.package(executable, output, internal=internal)
            with zipfile.ZipFile(output) as archive:
                names = set(archive.namelist())
                self.assertEqual(archive.read('astarot.exe'), b'MZ cpui')
        self.assertEqual(staged.name, 'astarot.exe')
        self.assertEqual(names, {'astarot.exe', 'astarot.vrmanifest', '_internal/fonts/NotoSansJP[wght].ttf'})


if __name__ == '__main__':
    unittest.main()
