#!/usr/bin/env python3
# SPDX-License-Identifier: MIT

"""Check Python catalogue templates in a rendered site or unpacked manual."""

import argparse
import ast
from collections import Counter
from html import unescape
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit

import render_tcl_reference


CODE = re.compile(r'<div class="catalogue-code">\s*<pre>(.*?)</pre>', re.DOTALL)
PROGRAM = re.compile(r'<a href="([^"]+)">Complete Python program</a>')


def require(condition, page, problem):
    if not condition:
        raise SystemExit(f"{page}: {problem}")


def check(site):
    root = site / "reference/python"
    require(root.is_dir(), root, "Python catalogue directory is missing")
    repo = Path(__file__).resolve().parents[1]
    expected = set()

    def record(path, title, body, api=None):
        require(path not in expected, path, "repeated renderer path")
        expected.add(path)

    render_tcl_reference.render(repo, "Python", record)
    actual = {page.relative_to(root).as_posix() for page in root.rglob("*.html")}
    for path in sorted(expected - actual):
        raise SystemExit(f"{path}: Python catalogue page is missing")
    allowed = render_tcl_reference.python_tmsh_aliases(repo)
    require(not actual - expected - allowed.keys(), root, "unexpected Python catalogue page")
    require(len({path.casefold() for path in expected}) == len(expected), root,
            "canonical Python catalogue paths collide on a case-insensitive filesystem")
    examples = site.resolve() / "bindings/python/examples"
    counts = Counter()
    for name in sorted(expected):
        path = Path(name)
        page = root / path
        if path.as_posix() == "catalogue.html":
            counts["catalogue"] += 1
            continue
        family = path.parts[0]
        source = page.read_text()
        require('<h2 id="system-context">' in source, path, "system context is missing")
        require('<figure id="system-diagram">' in source, path, "system diagram is missing")
        require(source.count('aria-label=') == 3, path, "system diagram must link its three components")
        require('href="python-example:' not in source, path, "unresolved complete-program link")
        excerpts = CODE.findall(source)
        programs = PROGRAM.findall(source)
        require(len(excerpts) == len(programs), path, "each code excerpt must link one complete program")
        for excerpt, href in zip(excerpts, programs):
            try:
                ast.parse(unescape(re.sub(r"<[^>]+>", "", excerpt)))
            except SyntaxError as error:
                raise SystemExit(f"{path}: invalid Python excerpt: {error}") from error
            target = (page.parent / unquote(urlsplit(href).path)).resolve()
            require(target.is_relative_to(examples) and target.is_file(), path,
                    "complete program must exist in the Python examples directory")
            counts["checked Python excerpts"] += 1
        if family == "rest" and len(path.parts) == 4:
            method = page.stem
            if method in {"get", "head", "options"}:
                require('<h2 id="python-definition">' in source, path, "Python definition is missing")
                require('<h3 id="python">' in source and 'class="catalogue-code"' in source,
                        path, "highlighted Python example is missing")
                member = f"bigip_control.driver.rest.Route.html#bigip_control.driver.rest.Route.{method}"
                require(member in source, path, "API link must target the actual Route method")
                counts["REST Python method"] += 1
            elif method not in {"index", "properties"}:
                require('<h2 id="binding-availability">' in source and '<h3 id="python">' not in source,
                        path, "native method must state its Python availability without a Python call")
                counts["REST reference-only method"] += 1
            elif method == "properties":
                require('id="property-' in source, path, "published properties have no fragment links")
                counts["REST property page"] += 1
        if family == "tmsh" and len(path.parts) == 4:
            if '<h2 id="binding-availability">' in source:
                counts["tmsh reference-only topic"] += 1
            else:
                require('class="catalogue-code"' in source, path, "managed tmsh example is missing")
                counts["tmsh managed topic"] += 1
        if family == "archive" and len(path.parts) > 2:
            require('<h3 id="python">' in source and 'class="catalogue-code"' in source,
                    path, "highlighted Python archive example is missing")
        ids = re.findall(r'\bid="([^"]+)"', source)
        require(len(ids) == len(set(ids)), path, "duplicate fragment IDs")
        counts[family] += 1
    for family in ("catalogue", "rest", "tmsh", "archive", "objects"):
        require(counts[family], root, f"{family} pages are missing")
    for group, number in sorted(counts.items()):
        print(f"{group}: {number}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path, help="directory with the native API and the portable manual")
    args = parser.parse_args()
    check(args.site)


if __name__ == "__main__":
    main()
