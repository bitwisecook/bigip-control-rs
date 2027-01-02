# SPDX-License-Identifier: MIT

"""Each Getting Started guide shows the output of the HTTPS exercise."""

from pathlib import Path

import pytest

ROOT = Path(__file__).parents[2]
OUTPUT = (ROOT / "fixtures/https-listener.txt").read_text()
GUIDES = [
    ROOT / "crates/control/docs/getting-started.md",
    *(
        ROOT / f"bindings/{language}/docs/getting-started.md"
        for language in ("c", "cpp", "go", "java", "js", "kotlin", "python", "ruby", "swift", "tcl")
    ),
]


@pytest.mark.parametrize("guide", GUIDES, ids=lambda guide: guide.parents[1].name)
def test_the_guide_shows_the_output_of_the_exercise(guide):
    assert f"```text\n{OUTPUT}```" in guide.read_text()
