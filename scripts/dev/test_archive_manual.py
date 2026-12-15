# SPDX-License-Identifier: MIT

"""Check that each archive projection has a native, runnable reference page."""

from pathlib import Path
import unittest

from render_archive_reference import BROWSER, FORMATS, PROGRAMS, archive_inventory, language_slug, render

ROOT = Path(__file__).resolve().parents[2]


class ArchiveManualTest(unittest.TestCase):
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
