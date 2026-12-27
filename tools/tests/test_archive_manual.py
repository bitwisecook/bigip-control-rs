# SPDX-License-Identifier: MIT

"""Each archive projection must have a reference page with an example that runs."""

from html import unescape
from pathlib import Path
import re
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

            def check_staged_readmes(_out, readmes, *, decorate):
                self.assertTrue(callable(decorate))
                for language in ("javascript", "typescript", "wasm"):
                    index = f"reference/{language}/archive/index.html"
                    self.assertIn(build["SITE"] + index, readmes[language].read_text())
                    self.assertFalse((out / index).exists())

            with patch("native_binding_docs.build", side_effect=check_staged_readmes):
                targets = build["build_extra_native_manuals"](out, {}, "main")
            for language in ("javascript", "typescript", "wasm"):
                with self.subTest(language=language):
                    self.assertIn((out / f"reference/{language}/archive/index.html", ""), targets)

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
                        elif language == "Python":
                            archive, suffix = path.removeprefix("archive/").split("/", 1)
                            fixture = "fixtures/archive-objects.scf" if archive == "scf" else f"/path/to/snapshot.{archive}"
                            program = "bindings/python/examples/adaptor/archive.py"
                            self.assertIn(f"python {program} {archive} {fixture}", body)
                            self.assertIn(f'href="python-example:{program}"', body)
                            self.assertEqual(api[1], "bigip_control.ArchiveDriver")
                            snippet = unescape(re.sub(r"<[^>]+>", "", body))
                            if suffix == "index.html":
                                self.assertIn(f"ArchiveDriver(Connection.file({fixture!r}), format={archive!r})", snippet)
                            else:
                                self.assertIn("/Tenant/App/", snippet)
                                self.assertIn("item = device.load(", snippet)
                                field_examples = {
                                    "virtual/destination.html": "print(item.destination)",
                                    "monitor/timeout.html": "print(item.timeout)",
                                    "rule/source.html": "print(item.definition)",
                                    "wide_ip/record_type.html": "print(item.ref.kind)",
                                }
                                self.assertIn(field_examples.get(suffix, "print("), snippet)
                        else:
                            self.assertIn("/Tenant/App", body)
                    else:
                        self.assertEqual(path, "archive/index.html")
                    pages.add(path)

                render(ROOT, language, page)
                self.assertEqual(pages, expected | {"archive/index.html"})


if __name__ == "__main__":
    unittest.main()
