#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Writes the statistics that a lab device gives over iControl REST in
catalogue/statistics-lab.toml.

usage: collect-statistics.py --lab EVERY-KIND.json

EVERY-KIND.json has the names and the JSON types in the `stats` reply of each
kind. It is not public. The pack has the kinds whose rows give the name of their
object, except those that catalogue/statistics.toml describes.

One read does not show if a number only increases, so its sort is `number`. The
unit is `bits` where the name says so, and else it is not known.
"""

import argparse
import json
import re
import tomllib
from pathlib import Path

CATALOGUE = Path(__file__).resolve().parent.parent / "catalogue"
OUTPUT = CATALOGUE / "statistics-lab.toml"
HEAD = """# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
#
# tools/collect-statistics.py writes this file. Do not edit it.

[source]
name = "statistics-lab"
origin = "Statistics replies of iControl REST on our lab devices with BIG-IP 21.1.0.4"
scope = "public"
layer = "reviewed"
"""
# The rows of these kinds are of the interfaces and VLANs below the object.
OTHER_ROWS = {"net/route-domain", "net/self", "net/stp"}
# The text of the object itself, which each row repeats.
IDENTITY = {"tmName", "typeId"}


def statistic_name(rest: str) -> str:
    """The name in the style of the catalogue: `clientside.curConns` gives
    `clientside.cur-conns`."""
    return re.sub(r"(?<=[a-z0-9])(?=[A-Z])", "-", rest).replace("_", "-").lower()


def record(name: str, id: str, facts: dict[str, str]) -> str:
    lines = [
        "",
        "[[record]]",
        'part = "tmstat"',
        f'record = "{name}"',
        f'id = "{id}"',
        "",
        "[record.facts]",
    ]
    lines += [
        f"{key if key.isalpha() else json.dumps(key)} = {json.dumps(value)}"
        for key, value in facts.items()
    ]
    return "\n".join(lines) + "\n"


def sort_of(rest: str, types: list[str]) -> str:
    if rest == "vsName":
        return "key"
    return "number" if types == ["int"] else "text"


def pack(kinds: dict, known: set[str]) -> str:
    out = [HEAD]
    for kind, lab in sorted(kinds.items()):
        properties = (lab.get("rest-show") or {}).get("properties") or {}
        values = sorted(properties.keys() - IDENTITY)
        if "tmName" not in properties or not values or kind in known | OTHER_ROWS:
            continue
        route = {"rest.route": f"/mgmt/tm/{kind}/stats", "rest.keys": "tmName=name"}
        out.append(record("rows", kind, route))
        for rest in values:
            facts = {"sort": sort_of(rest, properties[rest]["types"])}
            if facts["sort"] == "number" and re.search(r"\bbits(In|Out)$", rest):
                facts["unit"] = "bits"
            facts["rest"] = rest
            out.append(record("statistic", f"{kind}#{statistic_name(rest)}", facts))
    return "".join(out)


def described(folder: Path) -> set[str]:
    text = (folder / "statistics.toml").read_text()
    records = tomllib.loads(text)["record"]
    return {one["id"] for one in records if one["record"] == "rows"}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.partition("\n\n")[0])
    parser.add_argument("--lab", type=Path, required=True)
    arguments = parser.parse_args()
    kinds = json.loads(arguments.lab.read_text())["kinds"]
    OUTPUT.write_text(pack(kinds, described(CATALOGUE)))


if __name__ == "__main__":
    main()
