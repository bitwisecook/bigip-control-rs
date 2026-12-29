# SPDX-License-Identifier: MIT

"""Render explicitly linked diagrams and symbols in authored Markdown."""

from collections.abc import Callable
from functools import cache
from html import escape, unescape
from html.parser import HTMLParser
from pathlib import Path
import re
from subprocess import run
from xml.etree import ElementTree as ET


DIAGRAM = re.compile(
    r"<!-- diagram: linked (?P<name>[\w-]+) -->\s*"
    r'<p><img src="[^"]+"\s+alt="(?P<alt>[^"]+)"\s*/?></p>'
)
EXAMPLE = re.compile(
    r"<!-- example-links: (?P<name>[\w-]+) -->\s*"
    r'(?P<before><div class="sourceCode"[^>]*><pre\s+class="sourceCode (?P<lang>[a-zA-Z0-9_+-]+)">'
    r'<code class="sourceCode (?P=lang)">)'
    r"(?P<code>.*?)"
    r"(?P<after></code></pre></div>)",
    re.S,
)
SVG = "http://www.w3.org/2000/svg"
ET.register_namespace("", SVG)


def render(html: str, root: Path, links: dict, location: Callable[[str], str]) -> str:
    """Resolve repository-relative metadata destinations with location()."""

    def diagram(match):
        spec = links["diagram"][match["name"]]
        svg = ET.fromstring(_graph_svg(root / spec["source"]))
        expected = spec["nodes"]
        found = set()
        for node in svg.iter(f"{{{SVG}}}g"):
            if node.get("class") != "node":
                continue
            title = node.find(f"{{{SVG}}}title")
            if title is None or title.text not in expected:
                raise ValueError(f"{match['name']}: diagram node has no definition link")
            href = location(expected[title.text])
            found.add(title.text)
            node.remove(title)
            anchor = ET.SubElement(node, f"{{{SVG}}}a", {"href": href})
            for child in list(node):
                if child is not anchor:
                    anchor.append(child)
                    node.remove(child)
        if found != set(expected):
            raise ValueError(f"{match['name']}: unknown diagram nodes {set(expected) - found!r}")
        label = f"{match['name']}-{match.start()}-label"
        for element in svg.iter():
            if old := element.get("id"):
                element.set("id", f"{label}-{old}")
        svg.attrib.update({"aria-labelledby": label, "role": "group", "data-manual-diagram": "",
                           "style": "max-width: 100%; height: auto;"})
        title = ET.Element(f"{{{SVG}}}title", {"id": label})
        title.text = unescape(match["alt"])
        svg.insert(0, title)
        return ET.tostring(svg, encoding="unicode")

    def example(match):
        symbols = links["example"][match["name"]]
        code = match["code"]
        linkify = _CodeLinks(code, symbols, location)
        code = linkify.apply()
        return match["before"] + code + match["after"]

    html = DIAGRAM.sub(diagram, html)
    html = EXAMPLE.sub(example, html)
    if "<!-- diagram: linked " in html or "<!-- example-links: " in html:
        raise ValueError("A linked diagram or example does not have a supported rendered block")
    return html


@cache
def _graph_svg(source: Path) -> bytes:
    return run(["dot", "-Tsvg", str(source)], check=True, capture_output=True).stdout


class _CodeLinks(HTMLParser):
    """Wrap symbol tokens while preserving Pandoc's highlighting and line links."""

    skip_classes = frozenset({"ch", "co", "cv", "do", "st", "vs"})

    def __init__(self, source, symbols, location):
        super().__init__(convert_charrefs=False)
        self.source = source
        self.symbols = symbols
        self.location = location
        alternatives = "|".join(re.escape(symbol) for symbol in sorted(symbols, key=len, reverse=True))
        self.pattern = re.compile(rf"(?<![\w.])(?:{alternatives})(?![\w.])")
        self.starts = [0]
        for line in source.splitlines(keepends=True):
            self.starts.append(self.starts[-1] + len(line))
        self.skip = []
        self.changes = []

    def handle_starttag(self, tag, attrs):
        classes = set(dict(attrs).get("class", "").split())
        self.skip.append(tag == "a" or bool(classes & self.skip_classes))

    def handle_endtag(self, tag):
        self.skip.pop()

    def handle_data(self, data):
        if any(self.skip):
            return
        line, column = self.getpos()
        offset = self.starts[line - 1] + column
        for match in self.pattern.finditer(data):
            symbol = match[0]
            href = escape(self.location(self.symbols[symbol]), quote=True)
            self.changes.append((offset + match.start(), offset + match.end(), f'<a href="{href}">{symbol}</a>'))

    def apply(self):
        self.feed(self.source)
        self.close()
        parts = []
        start = 0
        for begin, end, markup in self.changes:
            parts.extend((self.source[start:begin], markup))
            start = end
        parts.append(self.source[start:])
        return "".join(parts)
