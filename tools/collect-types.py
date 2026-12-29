#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Writes the types and links that the replies of a device and F5's tmsh
reference prove, one pack for each module, in catalogue/types/.

usage: collect-types.py --lab EVERY-KIND.json --catalogue BIGIP.CATALOGUE
           [--shapes VALUE-SHAPES.json ...] [--examples EXAMPLES.json]
           [--objects OBJECTS.json]
           [--reference FOLDER] [MODULE ...]

EVERY-KIND.json has the properties of each kind with their JSON types, their
short words and the kinds that their links name. VALUE-SHAPES.json says what the
texts look like, such as an address. EXAMPLES.json has the example object that
iControl REST gives for each collection, with its defaults. OBJECTS.json has the
same form, but its objects have values of their own. None is public.
BIGIP.CATALOGUE is the compiled catalogue without these packs, from the build of bigip-adaptor. FOLDER
has the JSON pages that tmsh_reference.py reads, and type-links.toml has the
kinds that an option names. MODULE limits the packs that the tool writes.

A pack has only fact records: a `[[kind.field]]` would review the field, and the
kind would then lose each captured field that no pack reviewed. So a type here is
for reading, and permits no write.

A capability record permits writes for a kind, not for a field. So a field that the
REST tables give and that no reviewed pack of such a kind has gets
`unproven-write = "true"`: programs can read it, and the preview refuses a change.

A new field has `unstated = "unread"`: text can leave it out when it has its
default, and neither the example object nor a document here says which one. So a
field that text does not state is not known, and is not a field without a value.
A kind with a parent gets no default, because its objects take it from the parent.
A `default` row of type-facts.tsv wins over the default of F5's REST tables.

`closed` says that the keywords are all the words. The reference must give words
only, and each word that the lab shows must be one of them.

A `member` record has a property in a nested block, at each depth, such as
`ltm/virtual#persist/default`. Its form is `block` for one block, `blocks` for a
list of them, and `list` for a list of plain values. `key` names the member that
identifies an entry. The model reads a nested block as one text until it has a
form for the members.
"""

import argparse
import json
import re
import shlex
import tomllib
from collections import Counter, defaultdict
from collections.abc import Collection
from pathlib import Path
from urllib.parse import unquote

import tmsh_reference
from tmsh_reference import Option

OUTPUT = Path(__file__).resolve().parent.parent / "catalogue" / "types"
NO_FIELDS = {
    "kind",
    "selfLink",
    "fullPath",
    "generation",
    "name",
    "partition",
    "subPath",
}
# One object does not show each kind that the field can name.
WIDER = {
    "net/self#vlan": ["net/tunnels/tunnel", "net/vlan", "net/vlan-group"],
    "net/tunnels/tunnel#profile": ["net/tunnels/*"],
    "apm/policy/policy-item#agents/name": ["apm/policy/agent/*"],
    "sys/log-config/publisher#destinations/name": ["sys/log-config/destination/*"],
}
SECRET = re.compile(
    r"pass(word|wd|phrase)|secret|token$|hmac|private|community|credential", re.I
)
HEADER = """\
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
#
# Written by tools/collect-types.py. Types and links for reading.

[source]
name = "types-{module}"
origin = "{origin}"
scope = "public"
layer = "reviewed"
"""


PLAIN_NAMES = {"name", "partition", "sub-path", "full-path", "kind", "generation"}


def kebab(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "-", name).lower().replace("_", "-")


def read_catalogue(path: str) -> dict[tuple[str, str], dict[str, dict[str, str]]]:
    found: dict[tuple[str, str], dict[str, dict[str, str]]] = defaultdict(dict)
    for line in Path(path).read_text().splitlines():
        cells = line.split("\t")
        if len(cells) >= 3:
            found[cells[0], cells[1]][cells[2]] = dict(
                map(unquote, cell.split("=", 1)) for cell in cells[3:]
            )
    return found


def grouped(properties: dict, prefix: str = "") -> dict[str, dict]:
    """The facts of each property below a prefix, without the deeper ones."""
    below = {
        name.removeprefix(prefix): facts
        for name, facts in properties.items()
        if name.startswith(prefix)
    }
    return {
        name: facts for name, facts in below.items() if re.fullmatch(r"\w[\w-]*", name)
    }


def type_of(
    kind: str, path: str, facts: dict | None, reference: dict | None, kinds: set[str]
) -> dict:
    """The form of a property, and the kinds that it names."""
    types = facts["types"] if facts else []
    links = [
        link.removeprefix("/tm/").strip("/")
        for link in (reference or facts or {}).get("links", [])
    ]
    if types in ([], ["dict"]):
        if len(links) == 1 and links[0].startswith(f"{kind}/") and links[0] in kinds:
            return {"form": "parts", "to": links}
        return {}
    if types == ["str"]:
        if links and all(link in kinds for link in links):
            return {"form": "link", "to": WIDER.get(f"{kind}#{path}", sorted(links))}
        return {"form": "text"}
    return (
        {"form": {"int": "integer", "bool": "flag"}.get(types[0], "")}
        if len(types) == 1
        else {}
    )


def nested(kind: str, properties: dict, kinds: set[str]) -> dict[str, dict]:
    """The members of each nested block of a kind, by path."""
    members: dict[str, dict] = {}

    def walk(prefix: str, path: str) -> None:
        found = grouped(properties, prefix)
        for name in sorted(found):
            base = name.removesuffix("Reference")
            if base != name and base in found or path and base in NO_FIELDS - {"name"}:
                continue
            here = f"{path}{kebab(base)}"
            types = found[name]["types"]
            facts = type_of(
                kind, here, found.get(base), found.get(f"{base}Reference"), kinds
            )
            inside = next(
                (
                    below
                    for below in (f"{prefix}{name}[].", f"{prefix}{name}.")
                    if grouped(properties, below)
                ),
                None,
            )
            if types == ["list"]:
                facts = {"form": "blocks" if inside else "list"}
                entry = grouped(properties, inside) if inside else {}
                # A name that each entry has identifies the entry.
                if "name" in entry and entry["name"]["count"] == max(
                    f["count"] for f in entry.values()
                ):
                    facts["key"] = "name"
            elif types == ["dict"] and base == name:
                facts = {"form": "block"}
            is_link = base != name or facts.get("form") == "parts"
            if (
                path
                and facts.get("form")
                and not (facts["form"] == "text" and SECRET.search(base))
            ):
                members[here] = facts | {"rest": base}
            elif not path and inside and not is_link:
                members[here] = facts | {"rest": base}
            if inside and not is_link:
                walk(inside, f"{here}/")

    walk("", "")
    return members


LAB = "The JSON types and the links in the iControl REST replies of BIG-IP 21.1.0.4 in the lab"
REFERENCE = "F5's public tmsh reference of 21.1.0, https://docs.f5.com/cli/tmsh-reference/21.1.0/"
# Options of a command that no object keeps.
WORD = re.compile(r"-?\d+|[a-z][\w-]*", re.I)
COMMAND_ONLY = {"copy-from", "from-file", "place-after", "place-before"}
# The adaptor reads these entries from the text of their owner with a schema of
# its own, `text_entries` in codec.rs. A new property there is a member.
TEXT_ENTRIES = re.compile(
    r"ltm/data-group/internal[/#]records|ltm/policy[/#]rules|ltm/virtual[/#](policies|profiles)"
    r"|ltm/profile/client-ssl[/#]cert-key-chain|gtm/server[/#](devices|virtual-servers)"
    r"|gtm/pool/\w+[/#]members|gtm/wideip/\w+[/#]pools"
)
# What type-facts.tsv says about a property, and not about its type.
OURS = {"rest", "reviewed", "device"}
# These options name the same kind on each page that has them.
SAME_EVERYWHERE = {
    "app-service",
    "customization-group",
    "defaults-from",
    "log-publisher",
}
LINKED = {"link", "links"}
STRUCTURE = {"block", "blocks", "parts"}


def camel(name: str) -> str:
    first, *rest = re.split(r"[-_.]", name)
    return first + "".join(word[:1].upper() + word[1:] for word in rest)


class Links:
    """The kinds that an option of the reference names."""

    def __init__(self, table: dict, kinds: set[str]) -> None:
        self.table = table
        self.kinds = kinds

    def of(self, kind: str, path: str, option: Option) -> list[str]:
        place = f"{kind}#{path}"
        name = path.rsplit("/", 1)[-1]
        found = self.table["paths"].get(place)
        if found is None:
            plain = {"string", "name"}
            if not option.values or not any(
                value in plain or "name" in value or value in self.table["values"]
                for value in option.values
            ):
                return []
            names = self.table["modules"].get(kind.split("/")[0], {})
            found = names.get(name, self.table["names"].get(name))
        if found is None:
            found = next(
                (
                    self.table["values"][value]
                    for value in option.values
                    if value in self.table["values"]
                ),
                [],
            )
        targets = [kind if target == "@self" else target for target in found]
        if unknown := [
            target
            for target in targets
            if target not in self.kinds and not target.endswith("/*")
        ]:
            raise SystemExit(f"{place}: no kind has the name {', '.join(unknown)}")
        return sorted(targets)


def described(kind: str, path: str, option: Option, links: Links) -> dict:
    """The form that the reference gives an option."""
    targets = links.of(kind, path, option)
    if option.members and not targets:
        return (
            {"form": "blocks", "key": "name"} if option.is_list else {"form": "block"}
        )
    words = list(dict.fromkeys(option.words))
    if {"add", "delete"} <= set(words) and set(words) <= tmsh_reference.VERBS:
        return {"form": "list"}
    if targets:
        facts: dict = {"form": "links" if option.is_list else "link", "to": targets}
        others = [word for word in words if word != "none"]
        # The reference can give the names of the objects of F5 as words.
        return facts | (
            {"keywords": others}
            if others and not option.is_list and option.values
            else {}
        )
    values = [value for value in option.values if value != "none"]
    scalar = "text"
    if values and all(
        value.startswith(("integer", "unsigned integer")) for value in values
    ):
        scalar = "integer"
    elif values and all(
        re.fullmatch(r"ip(v[46])?([ -]?addr(ess)?)?", value) for value in values
    ):
        scalar = "address"
    elif values and any("prefix" in value or "netmask" in value for value in values):
        scalar = "network" if option.is_list or len(values) == 1 else "text"
    facts = {"form": scalar}
    if option.is_list:
        facts = {"form": "list"} | ({"items": scalar} if scalar != "text" else {})
        words = [word for word in words if word != "none"]
    if words and (len(words) > 1 or scalar != "text"):
        facts["keywords"] = words
        if not option.values and len({*words} - {"none"}) > 1:
            facts["closed"] = True
    return facts


def reference_facts(
    folder: str, links: Links, members: Collection[str] = ()
) -> dict[str, dict]:
    """The facts of each property, by `kind#path`. A block that has members in the
    catalogue stays a block, also if a kind has its name."""
    found: dict[str, dict] = {}
    kinds = links.kinds

    def walk(kind: str, options: dict[str, Option], above: str) -> None:
        for name, option in options.items():
            if PLACEHOLDER.search(name):
                continue
            name = RENAMED.get(name, name.replace("_", "-"))
            if name in COMMAND_ONLY or not above and kebab(camel(name)) in PLAIN_NAMES:
                continue
            path = f"{above}{name}"
            part = f"{kind}/{name}"
            if not above and part in kinds and f"{kind}#{path}" not in members:
                found[f"{kind}#{path}"] = {"form": "parts", "to": [part]}
                walk(part, option.members, "")
                continue
            found[f"{kind}#{path}"] = described(kind, path, option, links)
            walk(kind, option.members, f"{path}/")

    for kind, _, options in tmsh_reference.pages(Path(folder)):
        if kind in kinds:
            walk(kind, options, "")
    return found


def stated_facts(path: Path, kinds: set[str]) -> dict[str, dict]:
    """The facts of type-facts.tsv."""
    lines = [line for line in path.read_text().splitlines() if line[:1] != "#"]
    found: dict[str, dict] = defaultdict(dict)
    for line in lines[1:]:
        place, form, targets = line.split("\t")
        if place.split("#")[0] not in kinds:
            raise SystemExit(f"{path.name}: no kind has the name {place}")
        form, _, items = form.partition(":")
        if form in ("open", "closed"):
            found[place]["closed"] = form == "closed"
            if targets:
                found[place]["keywords"] = shlex.split(targets)
            continue
        if form in ("unit", "default", "rest"):
            found[place][form] = targets
            continue
        if form in ("reviewed", "device"):
            found[place][form] = True
            continue
        if form == "mention":
            found[place]["mention"] = "true"
            form = "link"
        found[place]["form"] = form
        if items:
            found[place]["items"] = items
        if targets:
            found[place]["to"] = sorted(targets.split())
    return found


def shape_facts(shapes: set[str], kinds: set[str]) -> dict:
    """The form that the texts of a property show."""
    shapes = shapes - {"none", "empty"}
    if shapes == {"date-time"}:
        return {"form": "time"}
    # The path of an address in a web page can be the name of a folder.
    if shapes == {"path"} and len(kinds) == 1 and kinds != {"sys/folder"}:
        return {"form": "link", "to": sorted(kinds)}
    if "address" in shapes and shapes <= {"address", "any", "any6"}:
        return {"form": "address"}
    if "network" in shapes and shapes <= {"network", "address", "any", "any6"}:
        return {"form": "network"}
    return {}


# A page that names what stands at a place, not a property.
PLACEHOLDER = re.compile(r"_(spec|aspect|name)$")
# The name that a page has for a property of another name.
RENAMED = {"dslite_tunnel": "dslite"}
# The adaptor reads the entries of these with code of its own.
OWN_READER = re.compile(r"ltm/policy[#/]|ltm/virtual#profiles$|gtm/(server|pool/\w+)#")
INTEGER_OR_WORD = {"integer", "word", "switch", "any"}


def joined(lab: dict, reference: dict, words: set[str], shapes: set[str]) -> dict:
    """The facts of the lab and of the reference. The lab decides the structure."""
    if not lab.get("form"):
        return dict(reference)
    if not reference:
        return dict(lab)
    form, told = lab["form"], reference["form"]
    facts = dict(lab)
    if form in STRUCTURE:
        return facts
    if form in LINKED:
        if told in LINKED and told != form:
            return facts
        if told in LINKED:
            facts["to"] = sorted({*lab["to"], *reference["to"]})
        return facts
    if form == "list":
        if told == "links":
            return {
                name: fact for name, fact in facts.items() if name != "form"
            } | reference
        if told == "list":
            facts |= reference
        if told == "text" and reference.get("closed"):
            # An empty list stands for `none`.
            words_told = reference["keywords"]
            facts["keywords"] = [word for word in words_told if word != "none"]
            if shapes <= {"none", "empty", "word"}:
                facts["closed"] = True
    elif form == "integer":
        # A number in a reply can stand for a word, such as `indefinite`.
        if told == "integer":
            facts |= reference
    elif form == "text" and told not in STRUCTURE | {"links"}:
        texts = shapes - {"none", "empty"}
        others = {word for word in words if not re.fullmatch(r"-?\d+|none", word)}
        if told == "integer" and texts <= INTEGER_OR_WORD and len(others) < 4:
            # A word of the lab stands beside the number.
            known = reference.get("keywords", [])
            facts |= reference
            if others or known:
                facts["keywords"] = known + sorted(others - {*known})
            return facts
        fits = {
            "address": texts <= {"address", "any", "any6"},
            "network": texts <= {"network", "address", "any", "any6"},
            "integer": texts <= {"integer"},
            "link": texts <= {"path", "text", "word", "default", "decimal", "all"},
        }
        if fits.get(told, True):
            facts |= reference
        if facts["form"] == "link" and "all" in words:
            facts["keywords"] = sorted({*facts.get("keywords", []), "all"})
        if facts["form"] == "address" and "any6" in shapes | words:
            facts["keywords"] = sorted({*facts.get("keywords", []), "any6"})
    if facts.get("closed") and not words <= set(facts["keywords"]):
        del facts["closed"]
        # The device decides the case of a word.
        same = {word.lower() for word in words - {*facts["keywords"]}}
        kept = [word for word in facts["keywords"] if word.lower() not in same]
        facts["keywords"] = kept + sorted(words - {*kept})
    return facts


def check_words(place: str, facts: dict, stated: dict) -> None:
    """Two words without a bar between them on a page look like one word."""
    known = stated.get("keywords", [])
    for word in facts.get("keywords", []):
        if re.search(r"\s", word) and word not in known:
            raise SystemExit(
                f"{place}: {word!r} has a space. Give its words in type-facts.tsv, "
                "in quotation marks if BIG-IP has a word with a space."
            )


def lines_of(part: str, record: str, name: str, facts: dict) -> list[str]:
    values = ", ".join(f"{fact} = {json.dumps(value)}" for fact, value in facts.items())
    return [
        "[[record]]",
        f'part = "{part}"',
        f'record = "{record}"',
        f'id = "{name}"',
        f"facts = {{ {values} }}",
        "",
    ]


def lab_facts(
    lab: dict, kinds: set[str], rest_names: dict[tuple[str, str], str]
) -> tuple[dict[str, dict], dict[str, str], dict[str, tuple[str, str]]]:
    """The facts that the replies show, the REST name of each property, and the
    REST kind and path of each one."""
    deep: dict[str, dict] = defaultdict(dict)
    origin: dict[str, list[tuple[str, str]]] = defaultdict(list)
    for kind, replies in lab.items():
        every = replies.get("rest-list", {}).get("properties", {})
        deep[kind] |= every
        origin[kind].append((kind, ""))
        for name, facts in every.items():
            for link in facts.get("links", []):
                part = link.removeprefix("/tm/")
                if (
                    "[]" not in name
                    and part.startswith(f"{kind}/")
                    and part in kinds
                    and len(facts["links"]) == 1
                ):
                    below = f"{name}[]."
                    deep[part] |= {
                        n.removeprefix(below): f
                        for n, f in every.items()
                        if n.startswith(below)
                    }
                    origin[part].append((kind, below))
    found: dict[str, dict] = {}
    rests: dict[str, str] = {}
    places: dict[str, tuple[str, str]] = {}
    for kind, every in deep.items():
        if kind not in kinds:
            continue
        top = grouped(every)
        members = nested(kind, every, kinds)
        for name, reply in top.items():
            base = name.removesuffix("Reference")
            if base in NO_FIELDS or name != base and base in top:
                continue
            field = rest_names.get((kind, base), f"{kind}#{kebab(base)}")
            found[field] = type_of(
                kind, kebab(base), top.get(base), top.get(f"{base}Reference"), kinds
            )
            block = members.get(kebab(base))
            if block and not found[field].get("form"):
                found[field] = {n: v for n, v in block.items() if n != "rest"}
            elif reply["types"] == ["list"]:
                found[field] = {"form": "list"}
            rests[field] = base
        for path, facts in members.items():
            if "/" in path:
                facts = dict(facts)
                rests[f"{kind}#{path}"] = facts.pop("rest")
                found[f"{kind}#{path}"] = facts
        for path in every:
            clean = re.sub(r"\[\]", "", path).replace(".", "/")
            for source, below in origin[kind]:
                places.setdefault(
                    f"{kind}#{kebab(clean).replace('/-', '/')}", (source, below + path)
                )
    return found, rests, places


class Names:
    """One name for each property. Two sources can write one name in two ways, such
    as `field-type1` and `fieldtype1`. The first one stays."""

    def __init__(self) -> None:
        self.known: dict[str, str] = {}

    def of(self, place: str) -> str:
        kind, _, path = place.partition("#")
        return self.known.setdefault(f"{kind}#{re.sub(r'[-_.]', '', path)}", place)

    def apply(self, facts: dict) -> dict:
        found: dict = {}
        for place, fact in facts.items():
            found.setdefault(self.of(place), fact)
        return found


def add_examples(lab: dict, examples: dict) -> dict[tuple[str, str], object]:
    """Adds the properties of the example objects to the replies, and gives the
    default of each one by its kind and REST path. A real reply wins."""
    defaults: dict[tuple[str, str], object] = {}

    def add(kind: str, found: dict, above: str, values: dict) -> None:
        for name, value in values.items():
            path = f"{above}{name}"
            if value is None or not above and name in NO_FIELDS:
                continue
            if isinstance(value, dict) and value.get("isSubcollection"):
                link = f"/tm/{kind}/{path}"
                facts = {"count": 1, "types": ["dict"], "links": [link]}
                found.setdefault(f"{path}Reference", facts)
                continue
            defaults[kind, path] = value
            words = [value] if isinstance(value, str) and WORD.fullmatch(value) else []
            facts = {"count": 1, "types": [type(value).__name__], "words": []}
            facts = found.setdefault(path, facts)
            facts["words"] = [*facts.get("words", []), *words]
            if isinstance(value, dict):
                add(kind, found, f"{path}.", value)

    for kind, reply in examples.items():
        if isinstance(reply["example"], dict):
            found = lab.setdefault(kind, {}).setdefault("rest-list", {})
            add(kind, found.setdefault("properties", {}), "", reply["example"])
    return defaults


def as_block(facts: dict) -> tuple[dict, dict]:
    """The block of a property that has members, and the facts of the name that
    each entry has. REST gives an entry of such a list as an object."""
    form = facts["form"]
    if form not in ("list", "links"):
        return {"form": "block"}, {}
    entry = {"form": "link" if form == "links" else facts.get("items", "text")}
    if form == "links":
        entry["to"] = facts["to"]
    return {"form": "blocks", "key": "name"}, entry


def with_default(facts: dict, default: object) -> dict:
    """A new field with the default of the example object."""
    if default in ("", []):
        return facts
    text = str(default).lower() if isinstance(default, bool) else str(default)
    unread = facts | {"unstated": "unread"}
    # A time or an address of the example is not a default of the device.
    if isinstance(default, (list, dict)) or not WORD.fullmatch(text):
        return unread
    if facts.get("closed") and text not in facts["keywords"]:
        return unread
    is_word = text in facts.get("keywords", [])
    if facts["form"] not in ("text", "integer", "flag") and not is_word:
        return unread
    return facts | {"default": text}


def evidence(
    place: tuple[str, str] | None, lab: dict, looks: list[dict]
) -> tuple[set[str], set[str], set[str]]:
    """The words, the shapes and the kinds that the lab shows for a property."""
    words: set[str] = set()
    shapes: set[str] = set()
    kinds: set[str] = set()
    if place:
        kind, path = place
        for name in (path, f"{path}[]"):
            seen = lab.get(kind, {}).get("rest-list", {}).get("properties", {})
            words |= set(seen.get(name, {}).get("words", []))
            for look in looks:
                facts = look.get(kind, {}).get("properties", {}).get(name, {})
                shapes |= set(facts.get("shapes", {}))
                matches = facts.get("kinds", {})
                count = sum(facts.get("types", {}).values())
                kinds |= {match for match, seen in matches.items() if seen == count}
    return words, shapes, kinds


def main() -> None:
    parser = argparse.ArgumentParser(description="Writes catalogue/types/.")
    parser.add_argument("--lab", required=True)
    parser.add_argument("--catalogue", required=True)
    parser.add_argument("--shapes", action="append", default=[])
    parser.add_argument("--examples")
    parser.add_argument(
        "--objects", help="examples with values of their own, not defaults"
    )
    parser.add_argument("--reference")
    parser.add_argument("module", nargs="*")
    arguments = parser.parse_args()
    lab = json.loads(Path(arguments.lab).read_text())["kinds"]
    looks = [json.loads(Path(path).read_text())["kinds"] for path in arguments.shapes]
    catalogue = read_catalogue(arguments.catalogue)
    kinds = set(catalogue["model", "kind"])
    models = catalogue["model", "field"]
    reviewed = {
        field.split("#")[0]
        for field, facts in models.items()
        if facts.get("reviewed") == "true"
    }
    rest_names = {
        (field.split("#")[0], facts["name"]): field
        for field, facts in catalogue["rest", "field"].items()
    }
    tools = Path(__file__).parent
    table = tomllib.loads((tools / "type-links.toml").read_text())
    links = Links(table, kinds)
    defaults: dict[tuple[str, str], object] = {}
    if arguments.examples:
        examples = json.loads(Path(arguments.examples).read_text())["kinds"]
        defaults = add_examples(lab, examples)
    if arguments.objects:
        add_examples(lab, json.loads(Path(arguments.objects).read_text())["kinds"])
    seen, rests, places = lab_facts(lab, kinds, rest_names)
    names = Names()
    names.apply(models)
    members = names.apply(catalogue["model", "member"])
    seen, rests, places = map(names.apply, (seen, rests, places))
    told: dict[str, dict] = {}
    stated: dict[str, dict] = {}
    if arguments.reference:
        told = names.apply(reference_facts(arguments.reference, links, members))
        stated = names.apply(stated_facts(tools / "type-facts.tsv", kinds))
        for place, facts in stated.items():
            before = told.get(place, {})
            if not before and place not in seen and place in models:
                # Only the REST tables have it, so its form comes from there.
                before = {"form": models[place].get("form", "text")}
            if facts.get("form", before.get("form")) != before.get("form"):
                before = {}
            facts = {n: v for n, v in facts.items() if n not in OURS}
            merged = {"form": "text"} | before | facts
            if facts.get("closed") and "form" not in facts:
                merged["form"] = {"address": "text"}.get(merged["form"], merged["form"])
            if "form" not in before | facts and "keywords" not in facts:
                continue
            told[place] = {n: v for n, v in merged.items() if v is not False}

    for place, facts in members.items():
        form = {"text": "link", "structure": "links"}.get(facts.get("form", ""))
        if place in seen or place in told or not form:
            continue
        kind, path = place.split("#")
        if targets := links.of(kind, path, Option(values=["name"])):
            told[place] = {"form": form, "to": targets}
    # The properties below a block that the lab or the REST tables show, and those
    # that only the text of a page has.
    shown, below = defaultdict(set), defaultdict(set)
    for place in seen.keys() | told.keys() | members.keys():
        owner, _, name = place.rpartition("/")
        if "#" in owner:
            below[owner].add(name)
            if place in seen or place in members:
                shown[owner].add(name)
    parents = {
        place
        for place in seen.keys() | told.keys() | models.keys()
        if place.endswith("#defaults-from")
    }
    packs: dict[str, dict[str, dict]] = defaultdict(dict)
    left: list[str] = []
    unwritten: list[str] = []
    dropped: set[str] = set()
    entries: dict[str, dict] = {}
    for place in sorted(seen.keys() | told.keys()):
        kind, path = place.split("#")
        if place.rpartition("/")[0] in dropped:
            dropped.add(place)
            continue
        words, shapes, matches = evidence(places.get(place), lab, looks)
        first = seen.get(place, {})
        # A parent has the kind of the object, also if another kind has the name.
        # A version looks like an address.
        if first.get("form") in ("text", "list") and not path.endswith(
            ("defaults-from", "version")
        ):
            look = shape_facts(shapes, matches - {kind})
            if first["form"] == "list" and look:
                look = (
                    look | {"form": "links"}
                    if look["form"] == "link"
                    else {"items": look["form"]}
                )
            first = first | look
        name = path.rsplit("/", 1)[-1]
        page = told.get(place, {})
        if name in SAME_EVERYWHERE and page.get("form", "text") == "text":
            page = {"form": "link", "to": links.of(kind, path, Option(values=["name"]))}
        table_form = stated.get(place, {}).get("form")
        if table_form and not words | shapes:
            # An empty reply says nothing against the table.
            if table_form not in STRUCTURE:
                first = {}
            elif table_form == "blocks":
                first, page = {}, {"form": "blocks", "key": "name"}
                entries.setdefault(f"{place}/name", {"form": "text"})
        if (
            place in models
            and (first.get("form"), page.get("form")) == ("list", "blocks")
            and not words | shapes
        ):
            # An empty list says nothing about its entries.
            first = {}
        facts = joined(first, page, words, shapes)
        if facts.get("form") == "list" and "keywords" not in facts:
            known = stated.get(place, {}).get("keywords", [])
            if known := [word for word in known if word != "none"]:
                facts["keywords"] = known
        if place in WIDER and facts.get("form") == "link":
            facts["to"] = WIDER[place]
        if not facts.get("form"):
            continue
        if below[place] and facts["form"] not in STRUCTURE:
            several = facts["form"] == "list" and below[place] != {"name"}
            if place not in models and (shown[place] or several):
                facts, entry = as_block(facts)
                if entry:
                    entries[f"{place}/name"] = entry
            elif not shown[place]:
                dropped.add(place)
        if place in entries and facts["form"] == "text":
            facts = entries[place]
        ours = stated.get(place, {})
        if unit := ours.get("unit"):
            facts["unit"] = unit
        known = models.get(place, {})
        rest = ours.get("rest") or rests.get(place, camel(name))
        if known.get("reviewed") == "true":
            block = facts if facts["form"] in ("block", "blocks") else None
            facts = (
                changed(place, known, facts)
                if ours.get("reviewed") and not block
                else {}
            )
            # The form of a reviewed field is in the pack that reviews it.
            facts.pop("form", None)
            if not block and not facts:
                continue
        elif not known and TEXT_ENTRIES.match(place):
            block, facts = facts, {}
        elif "/" not in path:
            block = facts if facts["form"] in ("block", "blocks") else None
            unproven = not (known or block or ours.get("reviewed")) and kind in reviewed
            # The page of a reviewed kind can have a second name for a field of the model.
            if unproven and (place not in seen or (kind, rest) in rest_names):
                left.append(place)
                continue
            facts = {} if block else changed(place, known, facts)
            # The kinds in type-facts.tsv win over the one in F5's REST reference.
            if known.get("to") and ours.get("to"):
                facts["to"] = ours["to"]
            if ours.get("reviewed") and "default" not in known or not known and facts:
                default = defaults.get(places.get(place, ("", "")))
                if default is None or f"{kind}#defaults-from" in parents:
                    facts["unstated"] = "unread"
                else:
                    facts = with_default(facts, default)
                if kind in reviewed:
                    facts["reviewed"] = "true"
            # The write permission is for the kind, and nothing showed a write of this field.
            if unproven and not (ours.get("device") or facts.get("device")):
                facts["unproven-write"] = "true"
                unwritten.append(place)
            if ours.get("device") and known.get("device") != "true":
                facts["device"] = "true"
                if "default" in known:
                    facts["unstated"] = "unread"
            # F5's REST tables name some defaults that a device does not have.
            default = ours.get("default")
            if default and default != known.get("default"):
                facts["default"] = default
                facts.pop("unstated", None)
        else:
            block = facts | ({"device": "true"} if ours.get("device") else {})
        new = block or facts
        if (
            not known
            and SECRET.search(rest)
            and new.get("form") == "text"
            and not (new.get("closed") or ours.get("keywords"))
        ):
            continue
        module = kind.split("/")[0]
        if facts and "/" not in path:
            packs[module][place, "field"] = facts | ({} if known else {"rest": rest})
        if block:
            packs[module][place, "member"] = block | {"rest": rest}
    for place, facts in entries.items():
        packs[place.split("/")[0]].setdefault(
            (place, "member"), facts | {"rest": "name"}
        )
    OUTPUT.mkdir(exist_ok=True)
    forms: Counter[tuple[str, str]] = Counter()
    for module, records in sorted(packs.items()):
        if arguments.module and module not in arguments.module:
            continue
        origin = f"{LAB}; {REFERENCE}" if arguments.reference else LAB
        lines = [HEADER.format(module=module, origin=origin)]
        for (place, record), facts in sorted(records.items()):
            rest = facts.pop("rest", None)
            check_words(place, facts, stated.get(place, {}))
            forms[record, facts.get("form", "words only")] += 1
            lines += lines_of("model", record, place, facts)
            if rest:
                lines += lines_of("rest", record, place, {"name": rest})
        (OUTPUT / f"{module}.toml").write_text("\n".join(lines))
    for (record, form), count in sorted(forms.items()):
        print(f"{record}\t{form}\t{count}")
    print(f"left for a review\t\t{len(left)}")
    print(f"no proven write\t\t{len(unwritten)}")


def changed(place: str, known: dict[str, str], facts: dict) -> dict:
    """The facts that add to those of the catalogue. Two that disagree stop its
    build, so a fact there stays."""
    if not known:
        return dict(facts)
    form = known.get("form", "text")
    if (
        form == "structure"
        and not OWN_READER.match(place)
        and facts["form"] in {"parts", "links", "list"}
    ):
        # The REST tables of F5 give only that the reply is an array.
        form = "text"
    if form not in ("text", facts["form"]):
        return {}
    new = {
        name: fact
        for name, fact in facts.items()
        if name not in known and name != "key"
    }
    if form != facts["form"]:
        new["form"] = facts["form"]
    if "keywords" in known:
        new.pop("closed", None)
    default = known.get("default")
    if new.get("closed") and default is not None and default not in facts["keywords"]:
        del new["closed"]
    if form == "text" == facts["form"] or new.get("form") or form == facts["form"]:
        return new
    return {}


if __name__ == "__main__":
    main()
