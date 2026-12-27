# SPDX-License-Identifier: MIT

"""Stage typed observation pages for catalogue fields with offline examples."""

from __future__ import annotations

import json
from pathlib import Path
import re
import shlex
import tomllib


EXAMPLE = "bindings/python/examples/adaptor/catalogue_observation.py"
GRAPH = "bindings/diagrams/python-model-observation.dot"
# These modules passed the scalar observation fixture sweep outside the
# runtime-only, non-keyed and unsupported field shapes listed below.
MODULES = (
    "analytics", "api_protection", "auth", "cli", "cloud", "cm", "gtm", "ilx",
    "live_update", "ltm", "net", "pem", "saas", "security", "sys", "util", "vcmp",
    "wam", "wom", "zonerunner",
)
RUNTIME_ONLY = {
    "cli/version",
    "ltm/persistence/persist-records",
    "ltm/profile/ramcache",
    "sys/clock",
    "sys/connection",
    "sys/console",
    "sys/disk/directory",
    "sys/fix-connection",
}
UNVERIFIED_FIELDS = {"ltm/data-group/external"}
NON_KEYED = {"security/firewall/on-demand-compilation"}
SAMPLE_FIELDS = {
    "gtm/rule": "definition",
    "ltm/rule": "definition",
    "sys/application/service": "state",
    "sys/application/template": "state",
    "sys/db": "value",
    "sys/provision": "cpu_ratio",
}
SAMPLE_NAMES = {"sys/db": "fixture.example", "sys/provision": "ltm"}


def scalar_example(fields, editable=False):
    candidates = [
        field for field in fields
        if field["shape"] in {"text", "integer", "words"}
        and (not editable or field.get("clear"))
    ]
    if not candidates:
        return None
    chosen = min(candidates, key=lambda field: (
        field["name"] != "description", field["shape"] != "words",
        field["shape"] != "integer", field["name"],
    ))
    shape = chosen["shape"]
    if shape == "words":
        sample = chosen["words"][0][1]
    elif shape == "integer":
        sample = 7
    else:
        sample = "example"
    return chosen, sample


def reviewed_projections(manifest_path):
    manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    reviews = manifest.get("projection_reviews", {})
    manual = (
        manifest["entities"].keys()
        | manifest.get("aliases", {}).keys()
        | manifest.get("implementation", {}).keys()
    )
    if overlap := reviews.keys() & manual:
        raise ValueError(f"Reviewed projections overlap authored references: {sorted(overlap)}")
    for symbol, review in reviews.items():
        prose = ("property", "context", "effect", "usage")
        if any(not isinstance(review.get(key), str) or not review[key].strip() for key in prose):
            raise ValueError(f"{symbol}: incomplete reviewed projection")
        if type(review.get("sample")) is not int:
            raise ValueError(f"{symbol}: reviewed projection requires an integer sample")
    return reviews


def observations(indexed: set[str], reviews=None):
    from bigip_control import _native

    reviews = reviews or {}
    result = {}
    for module in MODULES:
        qualified = f"bigip_control.model.{module}"
        for name, kind, access, _doc, _links, fields in _native.interface_module(module.replace("_", "-")):
            symbol = f"{qualified}.{name}"
            if symbol in indexed or kind in RUNTIME_ONLY | UNVERIFIED_FIELDS | NON_KEYED:
                continue
            selected = SAMPLE_FIELDS.get(kind)
            example = scalar_example(field for field in fields if not selected or field["name"] == selected)
            if example is None:
                continue
            chosen, sample = example
            review = reviews.get(symbol)
            if review:
                previous = chosen["name"]
                chosen = next((field for field in fields if field["name"] == review["property"]), None)
                if chosen is None or chosen["shape"] != "integer":
                    raise ValueError(f"{symbol}.{review['property']}: expected a catalogue integer field")
                sample = review["sample"]
            path = SAMPLE_NAMES.get(kind, "/P/example")
            command = (
                "python3", EXAMPLE, symbol, chosen["name"], chosen["id"], json.dumps(sample),
            )
            if path != "/P/example":
                command += ("--name", path)
            result[symbol] = {
                "module": qualified, "name": name, "kind": kind, "access": access,
                "property": chosen["name"], "field": chosen["id"], "value": sample, "path": path,
                "diagram": symbol.replace(".", "-").replace("_", "-").lower(),
                "command": shlex.join(command),
                "expected": f"{kind} {chosen['name']}: {sample}",
            }
            if review:
                result[symbol]["review"] = review
                if previous != chosen["name"]:
                    result[symbol]["previous_heading"] = f"read-{previous.replace('_', '-')}"
    if missing := reviews.keys() - result.keys():
        raise ValueError(f"Reviewed projection must use a generated observation: {sorted(missing)}")
    return result


def source_index(sources):
    pages = [sources / "index.rst", *sorted((sources / "catalogue").glob("*.rst"))]
    return {
        symbol for page in pages
        for symbol in re.findall(r"^   (bigip_control\.[\w.]+)\s*$", page.read_text(), re.M)
    }


def stage_index(sources, inventory, reference):
    if not inventory:
        return
    directory = sources / "catalogue"
    directory.mkdir(exist_ok=True)
    family = reference["filename"]
    title = reference["title"]
    intro = reference["intro"]
    template = reference["template"]
    by_module = {}
    for symbol, entry in sorted(inventory.items()):
        module = entry["module"]
        slug = f"{family}-{module.rpartition('.')[2]}"
        entry["index"] = f"/catalogue/{slug}"
        by_module.setdefault((module, slug), []).append(symbol)

    for (module, slug), symbols in sorted(by_module.items()):
        module_title = f"{module} {reference['group']}"
        body = (
            f"{module_title}\n{'=' * len(module_title)}\n\n"
            f":doc:`{title} <{family}>`\n\n"
            f".. autosummary::\n   :toctree: ../api\n   :template: autosummary/{template}.rst\n"
            "   :nosignatures:\n\n"
        )
        body += "".join(f"   {symbol}\n" for symbol in symbols)
        (directory / f"{slug}.rst").write_text(body, encoding="utf-8")

    overview = f"{title}\n{'=' * len(title)}\n\n{intro}\n\n.. toctree::\n   :maxdepth: 1\n\n"
    overview += "".join(f"   {slug}\n" for _module, slug in sorted(by_module))
    (directory / f"{family}.rst").write_text(overview, encoding="utf-8")
    with (sources / "index.rst").open("a", encoding="utf-8") as handle:
        handle.write(f"\n.. toctree::\n   :maxdepth: 1\n\n   catalogue/{family}\n")


def stage_reference(root, sources, inventory, reference, nodes_for):
    filename = reference["filename"]
    stage_index(sources, inventory, reference)
    (sources / f"generated_{filename}.json").write_text(json.dumps(inventory), encoding="utf-8")
    graph = (root / reference["graph"]).read_text(encoding="utf-8").rstrip().removesuffix("}")
    for symbol, entry in inventory.items():
        attributes = [
            f"    {node} [label={json.dumps(label)}, URL={json.dumps(f'../api/{page}.html#{anchor}')}, target=\"_top\"];"
            for node, (label, page, anchor) in nodes_for(symbol, entry).items()
        ]
        diagram = sources / "diagrams" / f"{entry['diagram']}.dot"
        diagram.write_text(graph + "\n".join(attributes) + "\n}\n", encoding="utf-8")

    source = root / reference["example"]
    (sources / "examples" / source.name).write_bytes(source.read_bytes())


def stage(root: Path, sources: Path):
    def nodes_for(symbol, entry):
        field = entry["property"]
        return {
            "load": ("Device.load", "bigip_control.Device", "bigip_control.Device.load"),
            "view": ("View.get", "bigip_control.View", "bigip_control.View.get"),
            "typed": (entry["name"], symbol, symbol),
            "field": (field, symbol, f"{symbol}.{field}"),
        }

    reference = {
        "filename": "observations", "title": "Generated object observations", "group": "observations",
        "intro": "Inspect fields from typed objects supplied by one view.",
        "template": "catalogue-observation", "example": EXAMPLE, "graph": GRAPH,
    }
    reviews = reviewed_projections(sources / "coverage.toml")
    stage_reference(root, sources, observations(source_index(sources), reviews), reference, nodes_for)
