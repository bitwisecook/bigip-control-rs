"""The manual of each language must contain the tmsh topics, with examples that run."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from render_rest_usage import reference_slug  # noqa: E402
from render_tcl_reference import REST_REFERENCE_LANGUAGES, TMSH_READS, TMSH_TOPOLOGY_PROGRAMS, render_tmsh  # noqa: E402
from binding_catalogue import tmsh_topics  # noqa: E402


ROOT = Path(__file__).resolve().parents[2]


class TmshManualTest(unittest.TestCase):
    def test_native_managed_pages_and_catalogue(self):
        topics = {
            "tmsh/topics/" + path.removeprefix("modules/"): title
            for path, title in tmsh_topics(ROOT)
        }
        for language in REST_REFERENCE_LANGUAGES:
            with self.subTest(language=language):
                visited = set()
                managed = set()

                def page(path, title, body, _parent, api=None):
                    if path not in topics:
                        return
                    self.assertNotIn(path, visited)
                    self.assertEqual(title, topics[path])
                    self.assertIn("https://clouddocs.f5.com/cli/tmsh-reference/", body)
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
                        self.assertIn("Binding availability: reference only.", body)
                        self.assertNotIn("<pre", body)

                render_tmsh(ROOT, page, language)
                self.assertEqual(visited, topics.keys())
                self.assertEqual(managed, TMSH_READS.keys())


if __name__ == "__main__":
    unittest.main()
