#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Checks that each package depends only on the layers below it.

The layers and the exceptions come from docs/design/layers.md. An arrow that
points up or sideways fails. A driver must not depend on the model. The two
packages that go away, bigip-device and bigip-model, are allowed only on the
edges listed here, so their use can only shrink. The parser of the text reader
is internal: code here reads tmsh text through `bigip_conf_tree::tmsh` only.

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
    "bigip-transport-waf-shell": 3,
    "bigip-driver-rest": 4,
    "bigip-driver-tmsh": 4,
    "bigip-driver-tmstat": 4,
    "bigip-driver-archive": 4,
    "bigip-driver-gui": 4,
    # Packages that use another driver: the iControl REST driver, or the raw
    # rows of the tmstat driver.
    "bigip-transport-shell-rest": 5,
    "bigip-driver-tmctl": 5,
    "bigip-driver-declared": 5,
    "bigip-driver-waf": 5,
    # Above the drivers.
    "bigip-planner": 6,
    "bigip-application": 6,
    "bigip-estate": 6,
    "bigip-adaptor": 7,
    "bigip-audit": 8,
    "bigip-execution": 8,
    "bigip-journal": 9,
    "bigip-orchestrator": 10,
    "bigip-control": 11,
    "bigip-control-protocol": 12,
    "bigip-control-interface": 12,
    "bigip-control-bridge": 13,
    # The C ABI of control.h. The other native extensions call it.
    "bigip-control-c": 13,
    "bigip-control-tcl": 14,
    "bigip-control-python": 13,
    "bigip-control-wasm": 13,
}

DRIVERS = {name for name in RANKS if name.startswith("bigip-driver-")}

# The packages that go away, and each edge that still uses them.
LEGACY = {"bigip-device", "bigip-model"}
LEGACY_EDGES = {
    ("bigip-control", "bigip-device"),
    ("bigip-control", "bigip-model"),
    ("bigip-device", "bigip-adaptor"),
    ("bigip-device", "bigip-archive"),
    ("bigip-device", "bigip-archive-input"),
    ("bigip-device", "bigip-conf-tree"),
    ("bigip-device", "bigip-driver-declared"),
    ("bigip-device", "bigip-model"),
    ("bigip-device", "bigip-profiler"),
    ("bigip-device", "bigip-secrets"),
    ("bigip-device", "bigip-transport-https"),
    ("bigip-device", "bigip-transport-ssh"),
    ("bigip-model", "bigip-call"),
    ("bigip-model", "bigip-conf-tree"),
    ("bigip-model", "bigip-object"),
    ("bigip-orchestrator", "bigip-model"),
    ("bigip-profiler", "bigip-model"),
}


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
        if source in LEGACY or target in LEGACY:
            if (source, target) not in LEGACY_EDGES:
                errors.append(f"{source} -> {target}: a new use of a package that goes away")
            continue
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
    stale = sorted(LEGACY_EDGES - set(edges))
    errors = check(edges) + internal_uses()
    for error in errors:
        print(f"error: {error}")
    for source, target in stale:
        print(f"error: {source} -> {target} is gone; remove it from LEGACY_EDGES")
    if errors or stale:
        return 1
    legacy = sum(1 for edge in edges if edge in LEGACY_EDGES)
    print(f"ok: {len(edges)} edges, {legacy} of them to packages that go away")
    return 0


if __name__ == "__main__":
    sys.exit(main())
