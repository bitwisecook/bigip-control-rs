# SPDX-License-Identifier: MIT

"""Stage native documentation for model enums with documented owner fields."""

from __future__ import annotations

import ast
import json
from pathlib import Path
import re
import runpy
import shlex


EXAMPLE = "bindings/python/examples/adaptor/catalogue_word.py"
GRAPH = "bindings/diagrams/python-model-word.dot"
OWNER = re.compile(r"``(?P<class_name>\w+)\.(?P<field>\w+)``")


def words(package: Path, indexed: set[str]):
    result = {}
    for stub in sorted((package / "model").glob("*.pyi")):
        module = f"bigip_control.model.{stub.stem}"
        tree = ast.parse(stub.read_text(encoding="utf-8"), filename=str(stub))
        for node in tree.body:
            if not isinstance(node, ast.ClassDef) or not any(
                isinstance(base, ast.Name) and base.id == "Word" for base in node.bases
            ):
                continue
            owner = OWNER.search(ast.get_docstring(node) or "")
            if owner is None:
                raise ValueError(f"{module}.{node.name}: generated enum has no owning field")
            owner_class = f"{module}.{owner['class_name']}"
            if owner_class not in indexed:
                continue
            symbol = f"{module}.{node.name}"
            values = {
                entry.targets[0].id: entry.value.value for entry in node.body
                if isinstance(entry, ast.Assign) and isinstance(entry.targets[0], ast.Name)
                and isinstance(entry.value, ast.Constant) and isinstance(entry.value.value, str)
            }
            if not values:
                raise ValueError(f"{symbol}: generated enum has no words")
            known = next(iter(values.values()))
            unknown = "__example_future_value__"
            if unknown in values.values():
                raise ValueError(f"{symbol}: choose a distinct example value for the unknown case")
            result[symbol] = {
                "module": module, "name": node.name, "owner": owner_class,
                "owner_name": owner["class_name"], "field": owner["field"],
                "values": values, "known": known, "unknown": unknown,
                "known_literal": repr(known), "unknown_literal": repr(unknown),
                "diagram": symbol.replace(".", "-").replace("_", "-").lower(),
                "command": shlex.join(("python3", EXAMPLE, symbol, known, unknown)),
                "expected": f"{known}: known\n{unknown}: unknown",
            }
    return result


def stage(root: Path, sources: Path):
    model_generator = runpy.run_path(str(Path(__file__).with_name("native_observations.py")))
    inventory = words(root / "bindings/python/python/bigip_control", model_generator["source_index"](sources))
    reference = {
        "filename": "words", "title": "Generated model vocabulary", "group": "vocabulary",
        "intro": "Inspect the string values of an observed field.", "template": "catalogue-word",
    }
    model_generator["stage_index"](sources, inventory, reference)
    (sources / "generated_words.json").write_text(json.dumps(inventory), encoding="utf-8")
    graph = (root / GRAPH).read_text(encoding="utf-8").rstrip().removesuffix("}")
    for symbol, entry in inventory.items():
        owner = entry["owner"]
        nodes = {
            "owner": (f"{entry['owner_name']}.{entry['field']}", owner, f"{owner}.{entry['field']}"),
            "model_word": (entry["name"], symbol, symbol),
            "known": ("Check is_known", symbol, f"{symbol}.is_known"),
        }
        attributes = [
            f"    {node} [label={json.dumps(label)}, URL={json.dumps(f'../api/{page}.html#{anchor}')}, target=\"_top\"];"
            for node, (label, page, anchor) in nodes.items()
        ]
        diagram = sources / "diagrams" / f"{entry['diagram']}.dot"
        diagram.write_text(graph + "\n".join(attributes) + "\n}\n", encoding="utf-8")
    source = root / EXAMPLE
    (sources / "examples" / source.name).write_bytes(source.read_bytes())
