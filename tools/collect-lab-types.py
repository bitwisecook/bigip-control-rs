#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Writes the types and links that the replies of a device prove, one pack for
each module, in catalogue/types/.

usage: collect-lab-types.py EVERY-KIND.json BIGIP.CATALOGUE

EVERY-KIND.json has the properties of each kind with their JSON types and the
kinds that their links name. It has no values and is not public. BIGIP.CATALOGUE
is the compiled catalogue without these packs, from the build of bigip-adaptor.

A pack has only fact records: a `[[kind.field]]` would review the field, and the
kind would then lose each captured field that no pack reviewed. So a type here is
for reading, and permits no write.

A new field has `unstated = "unread"`: text can leave it out when it has its
default, and no public document here says which one. So a field that text does not
state is not known, and is not a field without a value.

A `member` record has a property in a nested block, at each depth, such as
`ltm/virtual#persist/default`. Its form is `block` for one block, `blocks` for a
list of them, and `list` for a list of plain values. `key` names the member that
identifies an entry. The model reads a nested block as one text until it has a
form for the members.
"""

import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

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
# Written by tools/collect-lab-types.py. Types and links for reading.

[source]
name = "types-{module}"
origin = "The JSON types and the links in the iControl REST replies of BIG-IP 21.1.0.4 in the lab"
scope = "public"
layer = "reviewed"
"""


def kebab(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "-", name).lower().replace("_", "-")


def read_catalogue(path: str) -> dict[tuple[str, str], dict[str, dict[str, str]]]:
    found: dict[tuple[str, str], dict[str, dict[str, str]]] = defaultdict(dict)
    for line in Path(path).read_text().splitlines():
        cells = line.split("\t")
        if len(cells) >= 3:
            found[cells[0], cells[1]][cells[2]] = dict(
                cell.split("=", 1) for cell in cells[3:]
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


def main() -> None:
    lab = json.loads(Path(sys.argv[1]).read_text())["kinds"]
    catalogue = read_catalogue(sys.argv[2])
    kinds = set(catalogue["model", "kind"])
    models = catalogue["model", "field"]
    reviewed = {
        field.split("#")[0]
        for field, facts in models.items()
        if facts.get("reviewed") == "true"
    }
    left = []
    by_rest = {
        (field.split("#")[0], facts["name"]): field
        for field, facts in catalogue["rest", "field"].items()
    }
    properties: dict[str, dict] = defaultdict(dict)
    deep: dict[str, dict] = defaultdict(dict)
    for kind, replies in lab.items():
        every = replies.get("rest-list", {}).get("properties", {})
        properties[kind] |= grouped(every)
        deep[kind] |= every
        for name, facts in every.items():
            for link in facts.get("links", []):
                part = link.removeprefix("/tm/")
                if (
                    name.count("[]") == 0
                    and part.startswith(f"{kind}/")
                    and part in kinds
                    and len(facts["links"]) == 1
                ):
                    properties[part] |= grouped(every, f"{name}[].")
                    below = f"{name}[]."
                    deep[part] |= {
                        n.removeprefix(below): f
                        for n, f in every.items()
                        if n.startswith(below)
                    }
    records: dict[str, dict] = defaultdict(dict)
    for kind, found in properties.items():
        if kind not in kinds:
            continue
        for name in found:
            base = name.removesuffix("Reference")
            if base in NO_FIELDS or name != base and base in found:
                continue
            facts = type_of(
                kind, kebab(base), found.get(base), found.get(f"{base}Reference"), kinds
            )
            field = by_rest.get((kind, base), f"{kind}#{kebab(base)}")
            known = models.get(field, {})
            if not facts.get("form") or known.get("reviewed") == "true":
                continue
            # The model leaves out a new field of such a kind until a pack reviews it.
            if not known and kind in reviewed:
                left.append(field)
                continue
            if facts["form"] == "text" and (known or SECRET.search(base)):
                continue
            if (
                known.get("form", "text") not in ("text", facts["form"])
                or known.get("form") == facts["form"]
            ):
                continue
            records[kind.split("/")[0]][field] = facts | (
                {} if known else {"unstated": "unread", "rest": base}
            )
    members: dict[str, dict] = defaultdict(dict)
    for kind, found in properties.items():
        if kind in kinds:
            for path, facts in nested(kind, deep[kind], kinds).items():
                members[kind.split("/")[0]][f"{kind}#{path}"] = facts
    OUTPUT.mkdir(exist_ok=True)
    for module in sorted(records.keys() | members.keys()):
        fields = records[module]
        lines = [HEADER.format(module=module)]
        for field, facts in sorted(fields.items()):
            rest = facts.pop("rest", None)
            lines.append(
                f'[[record]]\npart = "model"\nrecord = "field"\nid = "{field}"\n\n[record.facts]'
            )
            lines.extend(
                f"{name} = {json.dumps(value)}" for name, value in facts.items()
            )
            lines.append("")
            if rest:
                lines.append(
                    f'[[record]]\npart = "rest"\nrecord = "field"\nid = "{field}"\nfacts = {{ name = "{rest}" }}\n'
                )
        for member, facts in sorted(members[module].items()):
            rest = facts.pop("rest")
            values = ", ".join(
                f"{name} = {json.dumps(value)}" for name, value in facts.items()
            )
            lines.append(
                f'[[record]]\npart = "model"\nrecord = "member"\nid = "{member}"\nfacts = {{ {values} }}\n'
            )
            lines.append(
                f'[[record]]\npart = "rest"\nrecord = "member"\nid = "{member}"\nfacts = {{ name = "{rest}" }}\n'
            )
        (OUTPUT / f"{module}.toml").write_text("\n".join(lines))
    forms = defaultdict(int)
    for fields in records.values():
        for facts in fields.values():
            forms[facts["form"]] += 1
    print(dict(forms))
    print(
        dict(
            Counter(
                facts["form"] for found in members.values() for facts in found.values()
            )
        )
    )
    print(f"left for a review: {len(left)}")


if __name__ == "__main__":
    main()
