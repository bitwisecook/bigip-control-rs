#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Checks that each package depends only on the layers below it.

The layers and the exceptions come from docs/design/layers.md. An arrow that
points up or sideways fails. A driver must not depend on the model. Code reads tmsh
text through the public `bigip_conf_tree::tmsh` interface.

Usage: python3 tools/check-layers.py
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
INTERNAL = re.compile(r"bigip_conf_tree::parser::(helpers|header)")


def internal_uses() -> list[str]:
    """Each use of the internal parser of the text reader."""
    found = []
    for folder in ("crates", "bindings"):
        for path in sorted((ROOT / folder).rglob("*.rs")):
            if "target" in path.parts:
                continue
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if INTERNAL.search(line):
                    relative = path.relative_to(ROOT)
                    found.append(f"{relative}:{number}: use bigip_conf_tree::tmsh, not the parser")
    return found

# The rank of each layer. A package may depend on a package of a lower rank.
RANKS: dict[str, int] = {
    "bigip-call": 0,
    # The other repositories.
    "bigip-object": 1,
    "bigip-archive": 1,
    "bigip-archive-input": 1,
    "bigip-catalogue": 2,
    "bigip-conf-tree": 2,
    "bigip-conf": 3,
    # Services that more than one layer uses.
    "bigip-secrets": 2,
    "bigip-profiler": 2,
    # Transports and drivers.
    "bigip-transport": 2,
    "bigip-transport-fixture": 3,
    "bigip-transport-https": 3,
    "bigip-transport-ssh": 3,
    "bigip-transport-file": 3,
    "bigip-transport-asm-shell": 3,
    "bigip-driver-rest": 4,
    "bigip-driver-tmsh": 4,
    "bigip-driver-tmctl": 4,
    "bigip-driver-tmstat": 4,
    "bigip-driver-archive": 4,
    "bigip-driver-tmui": 4,
    # Packages that use another driver: the iControl REST driver.
    "bigip-transport-shell-over-rest": 5,
    # Above the drivers.
    "bigip-planner": 5,
    "bigip-application": 6,
    "bigip-estate": 6,
    "bigip-adaptor": 7,
    "bigip-audit": 8,
    "bigip-execution": 8,
    "bigip-journal": 9,
    "bigip-orchestrator": 10,
    "bigip-control": 11,
    "bigip-control-protocol": 12,
    "bigip-control-generator": 12,
    "bigip-control-bridge": 13,
    # The C ABI of control.h. The other native extensions call it.
    "bigip-control-c": 13,
    "bigip-control-tcl": 14,
    "bigip-control-python": 13,
    "bigip-control-wasm": 13,
}

DRIVERS = {name for name in RANKS if name.startswith("bigip-driver-")}

def packages() -> list[dict]:
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(out)["packages"]


def check(edges: list[tuple[str, str]]) -> list[str]:
    errors = []
    for source, target in edges:
        if source not in RANKS:
            errors.append(f"{source}: no layer; add it to RANKS")
            continue
        if target not in RANKS:
            errors.append(f"{source} -> {target}: {target} has no layer; add it to RANKS")
            continue
        if source in DRIVERS and target == "bigip-object":
            errors.append(f"{source} -> {target}: a driver returns native replies, not the model")
        if RANKS[target] >= RANKS[source]:
            direction = "sideways" if RANKS[target] == RANKS[source] else "up"
            errors.append(f"{source} -> {target}: points {direction}")
    return errors


def main() -> int:
    edges = []
    for package in packages():
        for dependency in package["dependencies"]:
            if dependency["kind"] == "dev" or not dependency["name"].startswith("bigip-"):
                continue
            edges.append((package["name"], dependency["name"]))
    errors = check(edges) + internal_uses()
    for error in errors:
        print(f"error: {error}")
    if errors:
        return 1
    print(f"ok: {len(edges)} edges")
    return 0


if __name__ == "__main__":
    sys.exit(main())
