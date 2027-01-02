# SPDX-License-Identifier: MIT

"""The HTTPS exercise of the Getting Started guide, from creation to removal."""

import contextlib
import io
import runpy
import unittest
from pathlib import Path

ROOT = Path(__file__).parents[4]
EXAMPLE = ROOT / "bindings/python/examples/adaptor/https_listener.py"
GUIDE = ROOT / "bindings/python/docs/getting-started.md"


class HttpsListenerTest(unittest.TestCase):
    def test_the_guide_shows_the_output_of_the_exercise(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            runpy.run_path(str(EXAMPLE), run_name="__main__")
        self.assertEqual(len(output.getvalue().splitlines()), 3)
        self.assertIn(f"```text\n{output.getvalue()}```", GUIDE.read_text())


if __name__ == "__main__":
    unittest.main()
