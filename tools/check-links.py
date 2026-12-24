#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Checks each relative link in the Markdown files of the repository.

A link must name a file that exists, and an anchor must name a heading of that
file, with the slugs that GitHub makes. Links to other hosts are not checked, and
text in code is not a link.

Usage: python3 tools/check-links.py [paths...]
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LINK = re.compile(r"(?<!!)\[(?:[^\]\[]|\[[^\]]*\])*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
CODE = re.compile(r"(?<!`)(`+)(?!`).+?(?<!`)\1(?!`)")
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
FENCE = re.compile(r"^\s*(```|~~~)")
ANCHOR_TAG = re.compile(r"<a\s+(?:name|id)=\"([^\"]+)\"")


def slug(text: str) -> str:
    text = re.sub(r"`([^`]*)`", r"\1", text)
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = text.strip().lower()
    text = re.sub(r"[^\w\- ]", "", text)
    return text.replace(" ", "-")


def anchors(path: Path, cache: dict[Path, set[str]]) -> set[str]:
    if path in cache:
        return cache[path]
    found: set[str] = set()
    counts: dict[str, int] = {}
    fenced = False
    for line in path.read_text(encoding="utf-8").splitlines():
        if FENCE.match(line):
            fenced = not fenced
            continue
        if fenced:
            continue
        found.update(ANCHOR_TAG.findall(line))
        match = HEADING.match(line)
        if match:
            base = slug(match.group(2))
            number = counts.get(base, 0)
            counts[base] = number + 1
            found.add(base if number == 0 else f"{base}-{number}")
    cache[path] = found
    return found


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
    cache: dict[Path, set[str]] = {}
    errors = 0
    checked = 0
    for source in files(sys.argv[1:]):
        fenced = False
        for number, line in enumerate(source.read_text(encoding="utf-8").splitlines(), 1):
            if FENCE.match(line):
                fenced = not fenced
                continue
            if fenced:
                continue
            for target in LINK.findall(CODE.sub("`code`", line)):
                if re.match(r"^[a-z][a-z0-9+.-]*:", target) or target.startswith("//"):
                    continue
                path_part, _, anchor = target.partition("#")
                if path_part.endswith(".html"):
                    # A page of a generated manual; the manual build checks it.
                    continue
                checked += 1
                resolved = (source.parent / path_part).resolve() if path_part else source
                where = f"{source.relative_to(ROOT)}:{number}"
                if not resolved.exists():
                    print(f"{where}: no file {path_part}")
                    errors += 1
                    continue
                if anchor and resolved.suffix == ".md" and anchor not in anchors(resolved, cache):
                    print(f"{where}: no heading #{anchor} in {resolved.relative_to(ROOT)}")
                    errors += 1
    print(f"{checked} links, {errors} broken")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
