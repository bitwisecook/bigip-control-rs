# SPDX-License-Identifier: MIT

"""Apply the manual diagram theme to standalone SVG documents."""

from pathlib import Path
import re


DIAGRAM_CSS = (Path(__file__).with_name("_static") / "diagram-theme.css").read_text(encoding="utf-8")
SVG_START = re.compile(r"<(?P<prefix>[\w.-]+:)?svg(?=[\s>])(?P<attributes>[^>]*)>")


def apply_theme(path: Path) -> None:
    """Embed the palette so an SVG document follows the viewer's colour scheme."""
    source = path.read_text(encoding="utf-8")
    svg = SVG_START.search(source)
    if svg is None:
        raise ValueError(f"{path}: missing opening SVG element")
    attributes = svg["attributes"]
    prefix = svg["prefix"] or ""
    style = f'<{prefix}style data-manual-diagram-theme="">{DIAGRAM_CSS}</{prefix}style>'
    if "data-manual-diagram" in attributes:
        end = source.index(f"</{prefix}style>", svg.end()) + len(f"</{prefix}style>")
        if not source.startswith(f'<{prefix}style data-manual-diagram-theme="">', svg.end()):
            raise ValueError(f"{path}: missing embedded manual diagram stylesheet")
        themed = source[:svg.end()] + style + source[end:]
    else:
        opening = f'<{prefix}svg data-manual-diagram=""{attributes}>'
        themed = source[:svg.start()] + opening + style + source[svg.end():]
    if themed != source:
        path.write_text(themed, encoding="utf-8")


def theme_sphinx_diagrams(app, exception):
    if exception is None:
        for path in (Path(app.outdir) / "_images").glob("graphviz-*.svg"):
            apply_theme(path)
