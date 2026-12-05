"""Keep the static download site in sync with the desktop language menu."""
import re
import unittest
from string import Formatter

from build import ROOT, load_catalogs


class WebTranslations(unittest.TestCase):
    def test_desktop_language_order_and_labels(self):
        menu = (ROOT / "src/i18n.rs").read_text(encoding="utf-8").split("pub const MENU:", 1)[1]
        names = dict(re.findall(r'\(Self::(\w+), "([^"]+)"\)', menu.split("];", 1)[0]))
        mapping = (ROOT / "src/i18n/catalog.rs").read_text(encoding="utf-8")
        codes = dict(re.findall(r'Language::(\w+) => catalog!\("([^"]+)"', mapping))
        codes.update(Chinese="zh-CN", English="en-US")
        expected = [(codes[language], name) for language, name in names.items()]
        self.assertEqual(expected, [(code, row["name"]) for code, row in load_catalogs().items()])

    def test_translated_placeholders(self):
        for locale, messages in load_catalogs().items():
            for key, message in messages.items():
                with self.subTest(locale=locale, key=key):
                    fields = [field for _, field, _, _ in Formatter().parse(message) if field is not None]
                    self.assertEqual(fields, {"chapter": ["n"], "download": ["ext"]}.get(key, []))
