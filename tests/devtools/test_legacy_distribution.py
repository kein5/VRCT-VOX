"""Check the retained host against the contracts used by the native packages."""
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]


def load(name):
    return json.loads((ROOT / name).read_text(encoding="utf-8"))


class LegacyDistributionTests(unittest.TestCase):
    def test_product_identity_and_installer_options_are_unchanged(self):
        host = load("src-tauri/tauri.conf.json")
        product = load("distribution/product.json")
        for key in ("identifier", "productName", "mainBinaryName"):
            self.assertEqual(product[key], host[key])
        for key in ("publisher", "copyright", "shortDescription"):
            self.assertEqual(product["bundle"][key], host["bundle"][key])
        options = host["bundle"]["windows"]["nsis"]
        self.assertEqual(options.pop("template"), "../distribution/nsis/template.nsi")
        self.assertEqual(product["bundle"]["windows"]["nsis"], options)
        window = host["app"]["windows"][0]
        self.assertEqual([window[key] for key in ("width", "height", "minWidth", "minHeight")],
                         [870, 654, 400, 200])

    def test_url_scope_matches_the_native_app(self):
        capability = load("src-tauri/capabilities/vrct_capability.json")
        opener = next(item for item in capability["permissions"]
                      if isinstance(item, dict) and item.get("identifier") == "opener:allow-open-url")
        native = load("native/platform/data/url_scope.json")
        for key in ("allow", "deny"):
            self.assertEqual(native[key], [row["url"] if isinstance(row, dict) else row for row in opener[key]])
