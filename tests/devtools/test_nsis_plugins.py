"""The NSIS plugins kept in the repository are the ones the installer calls."""

from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[2]
PLUGINS = ROOT / "distribution/nsis/plugins/x86-unicode"
SOURCE = (ROOT / "distribution/nsis/template.nsi").read_text(encoding="utf-8")


class NsisPluginTests(unittest.TestCase):
    def test_every_plugin_in_the_repository_is_called_by_the_installer(self):
        # makensis packs only the plugins the script calls (Name::function). One that nothing calls
        # is only a binary in the repository: inetc, nsJSON and nsisunz stayed so after the
        # installer moved to NScurl, Windows' tar and a plain marker file.
        called = {name.lower() for name in re.findall(r"^\s*(\w+)::", SOURCE, re.MULTILINE)}
        plugins = sorted(PLUGINS.glob("*.dll"))
        self.assertTrue(plugins)
        for plugin in plugins:
            with self.subTest(plugin=plugin.name):
                self.assertIn(plugin.stem.lower(), called)


if __name__ == "__main__":
    unittest.main()
