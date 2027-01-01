#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Checks each relative link in the Markdown files of the repository.

A link must name a file that exists, and an anchor must name a heading of that
file, with the slugs that GitHub makes. Links to other hosts are not checked, and
text in code is not a link.

The Markdown parser is `markdown-it-py`, only for this tool:
pip install markdown-it-py==4.4.0

Usage: python3 tools/check-links.py [paths...]
"""

from __future__ import annotations

import subprocess
import sys
from functools import cache
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit

from markdown_it import MarkdownIt

ROOT = Path(__file__).resolve().parent.parent
PARSER = MarkdownIt("commonmark").enable("table")


def slug(text: str) -> str:
    return "".join(
        "-" if c == " " else c for c in text.strip().lower() if c.isalnum() or c in "_- "
    )


class Anchors(HTMLParser):
    """The names and the IDs of the HTML tags of a page."""

    def __init__(self) -> None:
        super().__init__()
        self.found: set[str] = set()

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        self.found.update(v for k, v in attrs if v and (k == "id" or (tag == "a" and k == "name")))


@cache
def parsed(path: Path) -> tuple[list[tuple[int, str]], set[str]]:
    """The links of a page with their line, and its anchors."""
    links: list[tuple[int, str]] = []
    html = Anchors()
    counts: dict[str, int] = {}
    heading = False
    for block in PARSER.parse(path.read_text(encoding="utf-8")):
        if block.type == "html_block":
            html.feed(block.content)
        for token in block.children or ():
            if token.type == "link_open":
                links.append(((block.map or [0])[0] + 1, str(token.attrs["href"])))
            elif token.type == "html_inline":
                html.feed(token.content)
        if heading:
            text = (t.content for t in block.children or () if t.type in ("text", "code_inline"))
            base = slug("".join(text))
            number = counts.get(base, 0)
            counts[base] = number + 1
            html.found.add(base if number == 0 else f"{base}-{number}")
        heading = block.type == "heading_open"
    return links, html.found


def files(paths: list[str]) -> list[Path]:
    if paths:
        return [Path(p).resolve() for p in paths]
    listed = subprocess.run(
        ["git", "ls-files", "-co", "--exclude-standard", "*.md"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split()
    return [ROOT / name for name in listed if (ROOT / name).exists()]


def main() -> int:
    errors = 0
    checked = 0
    for source in files(sys.argv[1:]):
        for number, target in parsed(source)[0]:
            url = urlsplit(target)
            # The manual build checks the pages of a generated manual.
            if url.scheme or url.netloc or url.path.endswith(".html"):
                continue
            checked += 1
            path, anchor = unquote(url.path), unquote(url.fragment)
            resolved = (source.parent / path).resolve() if path else source
            where = f"{source.relative_to(ROOT)}:{number}"
            if not resolved.exists():
                print(f"{where}: no file {path}")
                errors += 1
            elif anchor and resolved.suffix == ".md" and anchor not in parsed(resolved)[1]:
                print(f"{where}: no heading #{anchor} in {resolved.relative_to(ROOT)}")
                errors += 1
    print(f"{checked} links, {errors} broken")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
