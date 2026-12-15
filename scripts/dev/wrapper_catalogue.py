# SPDX-License-Identifier: MIT

"""Shared device reference inventory and verified managed tmsh projections."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TMSH = "https://clouddocs.f5.com/cli/tmsh-reference/latest/"
TMSH_READS = {
    "ltm monitor tcp": ("monitor", "interval timeout"),
    "ltm pool": ("pool", "members monitor_policy"),
    "ltm rule": ("rule", "source"),
    "ltm virtual": ("virtual", "destination pool rule_paths"),
}


def rest_routes(root=ROOT):
    return json.loads((root / "rust/tcl-bigip-rest/data/v21-routes.json").read_text())["routes"]


def route_methods(row):
    methods = set()
    for capture in row.get("captures", {}).values():
        methods.update(capture["exercised"], capture["allow"])
        if capture["options_status"] is not None:
            methods.add("OPTIONS")
    for item in row.get("templates", []):
        methods.update(item["documented"], item["advertised"], item["exercised"])
    for item in row.get("vendor", []):
        methods.update(item["methods"])
    return methods


def tmsh_topics(root=ROOT):
    lines = (root / "docs/reference/tmsh-v17-topics.tsv").read_text().splitlines()
    return [tuple(line.split("\t", 1)) for line in lines if line and not line.startswith("#")]
