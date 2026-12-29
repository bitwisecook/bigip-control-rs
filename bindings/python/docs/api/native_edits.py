# SPDX-License-Identifier: MIT

"""Stage native draft references from the compiled model catalogue."""

from __future__ import annotations

import json
from pathlib import Path
import runpy
import shlex


EXAMPLE = "bindings/python/examples/adaptor/catalogue_edit.py"
GRAPH = "bindings/diagrams/python-model-edit.dot"
model_generator = runpy.run_path(str(Path(__file__).with_name("native_observations.py")))


def edits(indexed: set[str]):
    from bigip_control import _native
    from bigip_control.model._catalogue import MODULES

    result = {}
    for module in MODULES:
        qualified = f"bigip_control.model.{module}"
        for name, kind, access, _doc, _links, fields in _native.interface_module(module.replace("_", "-")):
            edit_name = f"{name}Edit"
            symbol = f"{qualified}.{edit_name}"
            if access != "manage" or symbol in indexed:
                continue
            example = model_generator["scalar_example"](fields, editable=True)
            if example is None:
                continue
            chosen, sample = example
            path = "fixture.example" if kind == "sys/db" else "/P/example"
            command = (
                "python3", EXAMPLE, f"{qualified}.{name}", chosen["name"], chosen["clear"], json.dumps(sample),
            )
            if path != "/P/example":
                command += ("--name", path)
            result[symbol] = {
                "module": qualified, "name": edit_name, "owner": name, "kind": kind,
                "property": chosen["name"], "clear": chosen["clear"], "value": sample,
                "literal": repr(sample), "path": path, "command": shlex.join(command),
                "diagram": symbol.replace(".", "-").replace("_", "-").lower(),
                "expected": f"{kind} {chosen['name']}: {sample}; zero device requests",
            }
    return result


def stage(root: Path, sources: Path):
    def nodes_for(symbol, entry):
        field = entry["property"]
        clear = entry["clear"]
        return {
            "select": ("Transaction.edit", "bigip_control.Transaction", "bigip_control.Transaction.edit"),
            "draft": (entry["name"], symbol, symbol),
            "field": (field, symbol, f"{symbol}.{field}"),
            "clear": (clear, symbol, f"{symbol}.{clear}"),
            "commit": ("Transaction.commit", "bigip_control.Transaction", "bigip_control.Transaction.commit"),
        }

    reference = {
        "filename": "edits", "title": "Generated model drafts", "group": "drafts",
        "intro": "Create a typed draft, set a proposed value and choose when to submit a checked change.",
        "template": "catalogue-edit", "example": EXAMPLE, "graph": GRAPH,
    }
    inventory = edits(model_generator["source_index"](sources))
    model_generator["stage_reference"](root, sources, inventory, reference, nodes_for)
