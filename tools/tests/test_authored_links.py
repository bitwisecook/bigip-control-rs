# SPDX-License-Identifier: MIT

"""Render each page that has explicit links, as the site build does at its end."""

from pathlib import Path
import shutil
import subprocess
import sys
import tomllib

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import authored_links  # noqa: E402

LINKS = tomllib.loads((ROOT / "docs/guides/authored-links.toml").read_text())
TRACKED = subprocess.run(
    ["git", "ls-files", "*.md"], cwd=ROOT, check=True, capture_output=True, text=True
).stdout.split()
PAGES = [
    page for page in TRACKED
    if any(mark in (ROOT / page).read_text() for mark in ("<!-- diagram: linked ", "<!-- example-links: "))
]


@pytest.mark.skipif(not (shutil.which("pandoc") and shutil.which("dot")), reason="needs pandoc and Graphviz")
@pytest.mark.parametrize("page", PAGES)
def test_page_renders_with_its_links(page):
    def location(target):
        path = target.partition("#")[0]
        assert not path.startswith(("docs/", "bindings/", "crates/")) or (ROOT / path).exists(), target
        return target

    html = subprocess.run(
        ["pandoc", "--from=gfm", "--to=html5", str(ROOT / page)], check=True, capture_output=True, text=True
    ).stdout
    authored_links.render(html, ROOT, LINKS, location)
