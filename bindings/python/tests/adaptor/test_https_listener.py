# SPDX-License-Identifier: MIT

"""The HTTPS exercise of the Getting Started guide, from creation to removal."""

import contextlib
import io
import runpy
import unittest
from pathlib import Path

ROOT = Path(__file__).parents[4]
EXAMPLE = ROOT / "bindings/python/examples/adaptor/https_listener.py"
OUTPUT = ROOT / "fixtures/https-listener.txt"


class HttpsListenerTest(unittest.TestCase):
    def test_the_exercise_prints_what_the_guides_show(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            runpy.run_path(str(EXAMPLE), run_name="__main__")
        self.assertEqual(output.getvalue(), OUTPUT.read_text())


if __name__ == "__main__":
    unittest.main()
