# SPDX-License-Identifier: MIT

"""Stage native documentation for model enums with documented owner fields."""

from __future__ import annotations

import ast
import json
from pathlib import Path
import re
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
    index = sources / "index.rst"
    indexed = set(re.findall(r"^   (bigip_control\.[\w.]+)\s*$", index.read_text(), re.M))
    inventory = words(root / "bindings/python/python/bigip_control", indexed)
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
    if not inventory:
        return
    title = "Generated model vocabulary"
    with index.open("a", encoding="utf-8") as handle:
        handle.write(
            f"\n{title}\n{'~' * len(title)}\n\n"
            "Inspect the string values of an observed field.\n\n"
            ".. autosummary::\n   :toctree: api\n   :template: autosummary/catalogue-word.rst\n"
            "   :nosignatures:\n\n"
        )
        handle.write("".join(f"   {symbol}\n" for symbol in sorted(inventory)))
