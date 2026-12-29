# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Reads the syntax of F5's public tmsh reference: the value that each option of
a component takes, at each depth.

The input is a folder with one JSON file for each page, with `tmsh.syntax` in it. No page goes in the repository.
"""

import json
import re
import sys
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path

NAME = re.compile(r"[a-z][a-z0-9]*([-_.][a-z0-9]+)*$", re.I)
TOKEN = re.compile(r"\.\.\.|[][{}()|]|\"[^\"]*\"|[^][{}()|\s]+")
COMMAND = re.compile(r"^\s*(create|modify)\s+\S")
# The start of a block that takes a list.
VERB_BLOCK = re.compile(r"\b(add|delete|modify|replace-all-with)\s*\]\s*\{\s*$")
REPORT = re.compile(r"^\s*(show|save|send-mail)\s+report\s+(?=view-by)")
# The text after the options of `create` and `modify`.
END = re.compile(
    r"^\s*(edit|list|show|delete|reset-stats|generate|mv|cp|run|load|save|publish|install|start|stop|restart|send-mail|help|tmsh)\s"
    r"|^\s*[A-Z][A-Z/ -]{3,}\s*$"
)
# These are words where other words stand beside them, such as a protocol.
ALSO_WORDS = {"domain", "file", "host", "ip", "ipv4", "ipv6", "key", "network", "path", "service", "time", "uri", "url"}  # fmt: skip
VERBS = {"add", "delete", "modify", "replace-all-with", "none", "default"}
# The names that the syntax gives to a kind of value, beside words of the option.
VALUES = {
    "address", "addr", "date", "digits", "domain", "file", "filename", "glob", "hex", "host", "hostname", "int",
    "integer", "ip", "ipv4", "ipv6", "key", "list", "mac", "message", "name", "netmask", "network", "num", "number",
    "password", "path",  "port", "regex", "seconds", "service", "string", "text", "time", "uri", "url",
     "username", "value", "values",
}  # fmt: skip


@dataclass
class Option:
    """The value of one option."""

    words: list[str] = field(default_factory=list)
    values: list[str] = field(default_factory=list)
    is_list: bool = False
    members: dict[str, "Option"] = field(default_factory=dict)


def tokens_of(text: str) -> list[str]:
    # Some pages close a bracket with `>`.
    return TOKEN.findall(re.sub(r"\[(\w+)>", r"[\1]", text))


def group(tokens: list[str], start: int) -> tuple[list[str], int]:
    """The tokens in the brackets that open at `start`, and the place after them."""
    depth = 0
    for at in range(start, len(tokens)):
        depth += tokens[at] in "[{(" and len(tokens[at]) == 1
        depth -= tokens[at] in "]})" and len(tokens[at]) == 1
        if depth == 0:
            return tokens[start + 1 : at], at + 1
    return tokens[start + 1 :], len(tokens)


def alternatives(tokens: list[str]) -> list[list[str]]:
    parts: list[list[str]] = [[]]
    at = 0
    while at < len(tokens):
        if tokens[at] in ("[", "{", "("):
            _, after = group(tokens, at)
            parts[-1].extend(tokens[at:after])
            at = after
            continue
        if tokens[at] == "|":
            parts.append([])
        else:
            parts[-1].append(tokens[at])
        at += 1
    return [part for part in parts if part]


def is_word(text: str, are_types: bool, has_words: bool, underscores: int) -> bool:
    """Whether one of some alternatives is a word, and not a kind of value."""
    name = text.lower()
    if text.startswith("<") or name.endswith("-name"):
        return False
    # One name with an underscore is a placeholder, such as `profile_name`.
    if "_" in name and underscores < 4:
        return False
    return are_types or name not in VALUES or has_words and name in ALSO_WORDS


def add_value(option: Option, tokens: list[str]) -> None:
    """Adds the words and the kinds of value of the text in one pair of brackets."""
    found = alternatives([token for token in tokens if token != "..."])
    bare = {part[0].lower() for part in found if len(part) == 1}
    # A list of the types of a value has these as words.
    are_types = bare >= {"integer", "string"}
    underscores = sum("_" in name for name in bare)
    has_words = bool(bare - VALUES - {"none", "any", "default"})
    for part in found:
        if part[0] in ("[", "(") and group(part, 0)[1] == len(part):
            add_value(option, group(part, 0)[0])
        elif part[0] == "{":
            option.is_list = True
            add_value(option, group(part, 0)[0])
        elif any(token in "[]{}()" for token in part):
            option.values.append("".join(part).lower())
        elif (
            len(part) == 1
            and len(found) > 1
            and is_word(part[0], are_types, has_words, underscores)
        ):
            option.words.append(part[0].strip('"'))
        else:
            option.values.append(" ".join(part).lower())


def options_of(tokens: list[str]) -> dict[str, Option]:
    """The options of a block, in the order of the text."""
    found: dict[str, Option] = {}
    at = 0
    while at < len(tokens):
        name = tokens[at]
        at += 1
        if (
            not NAME.match(name)
            or at >= len(tokens)
            or tokens[at] not in ("[", "{", "(")
        ):
            continue
        option = Option()
        if tokens[at] in ("[", "("):
            inside, at = group(tokens, at)
            is_verb = (
                set(inside) - {"|"} <= VERBS and at < len(tokens) and tokens[at] == "{"
            )
            if not is_verb:
                add_value(option, inside)
        if at < len(tokens) and tokens[at] == "{":
            inside, at = group(tokens, at)
            add_block(option, inside)
        known = found.setdefault(name.lower(), option)
        if known is not option and not (known.words or known.values or known.members):
            found[name.lower()] = option
    return found


def add_block(option: Option, inside: list[str]) -> None:
    """Adds the content of braces: a list of values, a block, or a list of blocks."""
    # `{ { ... } ... }` is a list of blocks without a name.
    option.is_list = inside[:1] == ["{"] and inside[-1:] == ["..."]
    inside = [token for token in inside if token != "..."]
    while inside[:1] == ["{"] and group(inside, 0)[1] == len(inside):
        inside = group(inside, 0)[0]
    if inside[:1] and inside[0] in ("[", "("):
        option.is_list = True
        # `[name] { ... }` is an entry with settings.
        opened = next((at for at, token in enumerate(inside) if token == "{"), None)
        if opened is not None:
            option.members = options_of(group(inside, opened)[0]) or options_of(inside)
            if option.members:
                return
        settings = options_of(inside[group(inside, 0)[1] :])
        if settings:
            option.members = settings
        else:
            add_value(option, inside)
        return
    option.members = options_of(inside)
    # The entry itself can have a placeholder as its name.
    if len(option.members) == 1:
        [(name, entry)] = option.members.items()
        if name in VALUES and entry.members:
            option.is_list, option.members = True, entry.members
    if not option.members:
        option.is_list = True
        add_value(option, inside)


def closed_brackets(text: str) -> str:
    """Closes a bracket that a line leaves open before the next option starts."""
    kept: list[str] = []
    opened = owner = 0
    for line in text.splitlines():
        indent = len(line) - len(line.lstrip())
        if (
            opened > 0
            and indent <= owner
            and re.match(r"\s*[a-z][\w.-]*(\s+[\[{(]|\s*$)", line)
        ):
            kept[-1] += "]" * opened
            opened = 0
        if opened <= 0:
            opened, owner = 0, indent
        opened += line.count("[") - line.count("]")
        kept.append(line)
    return "\n".join(kept)


def closed_blocks(text: str) -> str:
    """Closes the blocks that a page leaves open, from the indent of its lines.

    A page that closes each block is not changed, because the indent is not always
    correct."""
    if text.count("{") <= text.count("}"):
        return text
    kept, opened = [], []
    for line in text.splitlines():
        indent = len(line) - len(line.lstrip())
        if re.match(r"\s*[a-z]", line):
            while opened and indent <= opened[-1]:
                opened.pop()
                kept.append("}")
        for token in TOKEN.findall(line):
            if token == "{":
                opened.append(indent)
            elif token == "}" and opened:
                opened.pop()
        kept.append(line)
    return "\n".join(kept + ["}"] * len(opened))


def closed_lists(text: str) -> str:
    """Closes a list that has no `}` before the next option of its block."""
    kept: list[str] = []
    # The indent of the option, and the braces and brackets open since its start.
    owner = start = opened = braces = 0
    is_open = has_entry = False
    for line in text.splitlines():
        indent = len(line) - len(line.lstrip())
        if (
            is_open
            and has_entry
            and (opened, braces, indent) == (0, 1, owner)
            and re.match(r"\s*[a-z][\w-]*(\s|$)", line)
        ):
            kept.append("}")
            is_open = False
        if opened <= 0:
            opened, start = 0, indent
        if VERB_BLOCK.search(line):
            is_open, has_entry, owner, braces = True, False, start, 0
        elif "[" in line or "{" in line:
            has_entry = True
        opened += line.count("[") - line.count("]")
        braces += line.count("{") - line.count("}")
        is_open = is_open and braces > 0
        kept.append(line)
    return "\n".join(kept)


def body_of(syntax: str) -> str:
    """The text of the options of `create` and `modify`."""
    kept, is_inside = [], False
    depth = start = 0
    for line in syntax.splitlines():
        indent = len(line) - len(line.lstrip())
        if COMMAND.match(line):
            is_inside = True
            depth, start = 0, indent
            kept.append("\n")
            # The options can be on the line of the command.
            kept.append(
                re.sub(r"^\s*(create|modify)(\s+[^\s\[{(]+)+(\s+\[[^]{]*\])?", "", line)
            )
        # An option can have the name of a command, such as `list`.
        elif END.match(line) and (depth <= 0 or indent <= start):
            is_inside = False
        elif is_inside:
            depth += line.count("{") - line.count("}")
            kept.append(line)
    return closed_brackets("\n".join(kept).replace("options:", ""))


def report_of(syntax: str) -> str:
    """The text of the options of a report, which no command creates."""
    kept, is_inside = [], False
    for line in syntax.splitlines():
        if REPORT.match(line):
            is_inside = True
            kept.append(REPORT.sub("", line))
        elif re.match(r"\s*[A-Z][A-Z/ -]{3,}\s*$", line):
            is_inside = False
        elif is_inside:
            kept.append(line)
    # Some pages write two words as `asc / desc`.
    return "\n".join(kept).replace("options:", "").replace(" / ", " | ")


def with_entities(options: dict[str, Option]) -> dict[str, Option]:
    """The options of a report. An entity such as `domain-name` is a word there."""
    drilldown = options.get("drilldown", Option()).members
    for option in (options.get("view-by"), drilldown.get("entity")):
        if option:
            option.words, option.values = [*option.words, *option.values], []
    return options


def pages(folder: Path) -> Iterator[tuple[str, str, dict[str, Option]]]:
    """The kind, the address and the options of each page."""
    for path in sorted(folder.rglob("index.json")):
        page = json.loads(path.read_text())
        tmsh = page.get("tmsh") or {}
        if not (syntax := tmsh.get("syntax")):
            continue
        # The folder of a page has the words of the component, such as `apm_aaa_ldap`.
        kind = path.parent.name.replace("_", "/")
        is_report = kind.endswith("/report")
        body = report_of(syntax) if is_report else body_of(syntax)
        options = options_of(tokens_of(closed_blocks(closed_lists(body))))
        yield (
            kind,
            page.get("source_url", ""),
            with_entities(options) if is_report else options,
        )


def rows(kind: str, options: dict[str, Option], above: str = "") -> Iterator[str]:
    """One line for each option: its place, whether it is a list, its words and its values."""
    for name, option in options.items():
        place = f"{above}{name}"
        shape = "list" if option.is_list else "block" if option.members else "value"
        yield "\t".join(
            [f"{kind}#{place}", shape, " ".join(option.words), "; ".join(option.values)]
        )
        yield from rows(kind, option.members, f"{place}/")


def main(arguments: list[str]) -> int:
    if not arguments:
        print("usage: tmsh_reference.py FOLDER [MODULE ...]", file=sys.stderr)
        return 2
    modules = set(arguments[1:])
    for kind, _, options in pages(Path(arguments[0])):
        if not modules or kind.split("/")[0] in modules:
            print("\n".join(rows(kind, options)) or f"{kind}\tno options")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
