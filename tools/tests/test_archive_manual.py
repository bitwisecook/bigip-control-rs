# SPDX-License-Identifier: MIT

"""Each archive projection must have a reference page with an example that runs."""

from pathlib import Path
from runpy import run_path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from render_archive_reference import BROWSER, FORMATS, PROGRAMS, archive_inventory, language_slug, render  # noqa: E402


ROOT = Path(__file__).resolve().parents[2]


class ArchiveManualTest(unittest.TestCase):
    def test_native_readmes_link_to_generated_archive_indexes(self):
        build = run_path(str(ROOT / "tools/build-binding-docs.py"))
        with TemporaryDirectory() as work:
            out = Path(work)

            def check_staged_readmes(_out, readmes):
                for language in ("javascript", "typescript", "wasm"):
                    index = f"reference/{language}/archive/index.html"
                    self.assertIn(build["SITE"] + index, readmes[language].read_text())
                    self.assertFalse((out / index).exists())

            with patch("native_binding_docs.build", side_effect=check_staged_readmes):
                targets = build["build_extra_native_manuals"](out, {}, "main")
            self.assertEqual(len(targets), 7)

    def test_formats_and_projected_fields(self):
        inventory = archive_inventory(ROOT)
        expected = {
            f"archive/{archive}/{suffix}.html"
            for archive in FORMATS
            for suffix in ("index", *(f"{kind}/{field}" for kind, fields in inventory.items() for field in fields))
        }
        for language in (*PROGRAMS, BROWSER):
            with self.subTest(language=language):
                pages = set()

                def page(path, title, body, parent, api=None):
                    self.assertNotIn(path, pages)
                    if api:
                        self.assertIn(f'id="{language_slug(language)}"', body)
                        if language == BROWSER:
                            self.assertIn("archive.mjs", body)
                            self.assertIn("selected", body)
                        else:
                            self.assertIn("/Tenant/App", body)
                    else:
                        self.assertEqual(path, "archive/index.html")
                    pages.add(path)

                render(ROOT, language, page)
                self.assertEqual(pages, expected | {"archive/index.html"})


if __name__ == "__main__":
    unittest.main()
