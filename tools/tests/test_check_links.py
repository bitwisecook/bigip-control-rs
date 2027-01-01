# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import importlib.util
import tempfile
import unittest
from pathlib import Path

TOOL = Path(__file__).resolve().parents[1] / "check-links.py"
PAGE = """# A `code` heading [with a link](other.md)

## Twice

## Twice

<a id="own"></a>
`[no](link.md)` and [a *link*][one]

```
[no](link.md)
# No heading
```

[one]: other.md#part
"""


@unittest.skipUnless(importlib.util.find_spec("markdown_it"), "needs markdown-it-py")
class Links(unittest.TestCase):
    def test_the_links_and_the_anchors_of_a_page(self):
        spec = importlib.util.spec_from_file_location("check_links", TOOL)
        tool = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(tool)
        with tempfile.TemporaryDirectory() as folder:
            page = Path(folder, "page.md")
            page.write_text(PAGE, encoding="utf-8")
            links, anchors = tool.parsed(page)
        self.assertEqual([target for _, target in links], ["other.md", "other.md#part"])
        self.assertEqual(anchors, {"a-code-heading-with-a-link", "twice", "twice-1", "own"})


if __name__ == "__main__":
    unittest.main()
