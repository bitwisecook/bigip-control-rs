"""The manual of each language must contain the tmsh topics, with examples that run."""

import sys
import unittest
from pathlib import Path
from urllib.parse import urljoin

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from render_rest_usage import reference_slug  # noqa: E402
from render_tcl_reference import (  # noqa: E402
    REST_REFERENCE_LANGUAGES, TMSH_READS, TMSH_TOPOLOGY_PROGRAMS, python_tmsh_aliases, render_tmsh,
)
from binding_catalogue import TMSH, tmsh_topics  # noqa: E402


ROOT = Path(__file__).resolve().parents[2]


class TmshManualTest(unittest.TestCase):
    def test_native_managed_pages_and_catalogue(self):
        topics = {
            "tmsh/topics/" + path.removeprefix("modules/"): (path, title)
            for path, title in tmsh_topics(ROOT)
        }
        for language in REST_REFERENCE_LANGUAGES:
            with self.subTest(language=language):
                visited = set()
                managed = set()
                aliases = python_tmsh_aliases(ROOT) if language == "Python" else {}
                expected = {aliases.get(path, path): topic for path, topic in topics.items()}
                if language == "Python":
                    self.assertEqual(len(expected), len(topics))
                    self.assertEqual(len(expected), len({path.casefold() for path in expected}))
                    for old, new in aliases.items():
                        self.assertIn(old.casefold(), expected)
                        self.assertNotIn(new, topics)

                def page(path, title, body, _parent, api=None):
                    if not path.startswith("tmsh/topics/"):
                        return
                    self.assertNotIn(path, visited)
                    self.assertIn(path, expected)
                    vendor_path, expected_title = expected[path]
                    self.assertEqual(title, expected_title)
                    self.assertIn(urljoin(TMSH, vendor_path), body)
                    visited.add(path)
                    if title in TMSH_READS:
                        self.assertIsNotNone(api)
                        self.assertIn(f'id="{reference_slug(language)}"', body)
                        if language in TMSH_TOPOLOGY_PROGRAMS:
                            self.assertIn("BIGIP_TMSH_TRANSPORT=ssh", body)
                            self.assertIn("BIGIP_TMSH_TRANSPORT=rest", body)
                        managed.add(title)
                    else:
                        self.assertIsNone(api)
                        if language == "Python":
                            self.assertIn("<h2>Binding availability</h2>", body)
                            self.assertIn("This topic describes vendor syntax.", body)
                            self.assertIn("The Python managed adaptor does not expose a dedicated operation for it.", body)
                        else:
                            self.assertIn("Binding availability: reference only.", body)
                        self.assertNotIn("<pre", body)

                render_tmsh(ROOT, page, language)
                self.assertEqual(visited, expected.keys())
                self.assertEqual(managed, TMSH_READS.keys())


if __name__ == "__main__":
    unittest.main()
