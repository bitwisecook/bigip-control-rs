# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Changes to HTML pages, found with the parser of the standard library.

Each function keeps the text of the page as it is, except for the tags that it
changes. A changed start tag is written again from its attributes.
"""

from __future__ import annotations

from html import escape
from html.parser import HTMLParser


class _Tags(HTMLParser):
    """Records the offset, the end and the attributes of each tag."""

    def __init__(self, text: str) -> None:
        super().__init__(convert_charrefs=True)
        self.starts = [0]
        for line in text.splitlines(keepends=True):
            self.starts.append(self.starts[-1] + len(line))
        self.text = text
        self.tags: list[tuple[str, str, int, int, list[tuple[str, str | None]], bool]] = []
        self.data: list[tuple[int, str]] = []
        self.feed(text)
        self.close()

    def _offset(self) -> int:
        line, column = self.getpos()
        return self.starts[line - 1] + column

    def handle_starttag(self, tag, attrs):
        start = self._offset()
        self.tags.append(("start", tag, start, start + len(self.get_starttag_text()), attrs, False))

    def handle_startendtag(self, tag, attrs):
        start = self._offset()
        self.tags.append(("start", tag, start, start + len(self.get_starttag_text()), attrs, True))

    def handle_endtag(self, tag):
        start = self._offset()
        self.tags.append(("end", tag, start, self.text.index(">", start) + 1, [], False))

    def handle_data(self, data):
        self.data.append((self._offset(), data))


def _start_tag(tag: str, attrs: list[tuple[str, str | None]], closed: bool) -> str:
    parts = [tag]
    for name, value in attrs:
        parts.append(name if value is None else f'{name}="{escape(value, quote=True)}"')
    return "<" + " ".join(parts) + (" />" if closed else ">")


def _splice(text: str, changes: list[tuple[int, int, str]]) -> str:
    out, at = [], 0
    for start, end, replacement in sorted(changes):
        out.append(text[at:start])
        out.append(replacement)
        at = end
    out.append(text[at:])
    return "".join(out)


def links(text: str, change) -> str:
    """Gives `change(attribute, value)` each `href` and `src` value.

    It returns the new value, or `None` to keep the value.
    """
    changes = []
    for kind, tag, start, end, attrs, closed in _Tags(text).tags:
        if kind != "start":
            continue
        new, changed = [], False
        for name, value in attrs:
            if name in ("href", "src") and value is not None:
                target = change(name, value)
                if target is not None and target != value:
                    value, changed = target, True
            new.append((name, value))
        if changed:
            changes.append((start, end, _start_tag(tag, new, closed)))
    return _splice(text, changes)


def link_titles(text: str, choose) -> str:
    """Add link titles selected from each href, preserving existing titles."""
    changes = []
    for kind, tag, start, end, attrs, closed in _Tags(text).tags:
        attributes = dict(attrs)
        if kind != "start" or tag != "a" or "title" in attributes or not attributes.get("href"):
            continue
        title = choose(attributes["href"])
        if title:
            changes.append((start, end, _start_tag(tag, [*attrs, ("title", title)], closed)))
    return _splice(text, changes)


def _elements(parsed: _Tags, tag: str, cls: str | None):
    """Gives the start and the end tag of each element with this tag and class.

    The elements do not nest.
    """
    open_at = None
    for kind, name, start, end, attrs, closed in parsed.tags:
        if name != tag:
            continue
        if kind == "start" and open_at is None:
            classes = (dict(attrs).get("class") or "").split()
            if (cls is None or cls in classes) and not closed:
                open_at = (start, end, attrs)
        elif kind == "end" and open_at is not None:
            yield open_at, (start, end)
            open_at = None


def replace(text: str, tag: str, cls: str | None, change) -> str:
    """Replaces each element with this tag and class with `change(inner)`.

    `inner` is the text of the element, with its character references decoded.
    """
    parsed = _Tags(text)
    changes = []
    for (start, inner, _), (close, end) in _elements(parsed, tag, cls):
        content = "".join(data for at, data in parsed.data if inner <= at < close)
        changes.append((start, end, change(content)))
    return _splice(text, changes)


def unwrap(text: str, tag: str, cls: str | None) -> str:
    """Removes the start and the end tag of each element with this tag and class."""
    changes = []
    for (start, inner, _), (close, end) in _elements(_Tags(text), tag, cls):
        changes += [(start, inner, ""), (close, end, "")]
    return _splice(text, changes)


def add_id(text: str, tag: str, choose) -> str:
    """Gives each element with this tag an `id` from `choose(tags)`.

    `tags` are the start tags in the element, as (tag, attributes, text)
    triples, where text is the text just after the start tag. `choose`
    returns the ID or `None`.
    """
    parsed = _Tags(text)
    data = dict(parsed.data)
    changes = []
    for (start, inner, attrs), (close, _) in _elements(parsed, tag, None):
        inside = [
            (name, dict(a), data.get(end, ""))
            for kind, name, at, end, a, _ in parsed.tags
            if kind == "start" and inner <= at < close
        ]
        value = choose(inside)
        if value is not None and "id" not in dict(attrs):
            changes.append((start, inner, _start_tag(tag, [*attrs, ("id", value)], False)))
    return _splice(text, changes)
