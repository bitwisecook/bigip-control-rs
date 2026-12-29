# SPDX-License-Identifier: MIT

"""Stage native documentation for the string enums of model and document fields."""

from __future__ import annotations

import ast
import json
from pathlib import Path
import re
import runpy
import shlex


EXAMPLE = "bindings/python/examples/adaptor/catalogue_word.py"
GRAPH = "bindings/diagrams/python-model-word.dot"
DOCUMENT_MODULES = (
    ("as3", "AS3"),
    ("onboarding", "Declarative Onboarding"),
    ("fast", "FAST"),
    ("iapps", "iApps"),
    ("iapps_lx", "iApps LX"),
    ("declarative_api", "Declarative API"),
)
OWNER = re.compile(r"``(?P<class_name>\w+)\.(?P<field>\w+)``")


def enum_values(node):
    if not any(isinstance(base, ast.Name) and base.id == "Word" for base in node.bases):
        return None
    return {
        entry.targets[0].id: entry.value.value for entry in node.body
        if isinstance(entry, ast.Assign) and isinstance(entry.targets[0], ast.Name)
        and isinstance(entry.value, ast.Constant) and isinstance(entry.value.value, str)
    }


def field_types(node):
    return {
        field.name: {part.id for part in ast.walk(field.returns) if isinstance(part, ast.Name)}
        for field in node.body if isinstance(field, ast.FunctionDef) and field.returns is not None
    }


def model_words(package: Path, indexed: set[str]):
    result = {}
    definitions = {}
    for stub in sorted((package / "model").glob("*.pyi")):
        module = f"bigip_control.model.{stub.stem}"
        tree = ast.parse(stub.read_text(encoding="utf-8"), filename=str(stub))
        classes = {node.name: node for node in tree.body if isinstance(node, ast.ClassDef)}
        for node in classes.values():
            if (values := enum_values(node)) is None:
                continue
            symbol = f"{module}.{node.name}"
            owner = OWNER.search(ast.get_docstring(node) or "")
            if owner is None:
                raise ValueError(f"{symbol}: generated enum has no owning field")
            owner_class = f"{module}.{owner['class_name']}"
            fields = field_types(classes[owner["class_name"]])
            if node.name not in fields.get(owner["field"], ()):
                raise ValueError(f"{symbol}: {owner_class}.{owner['field']} uses a different type")
            if owner_class not in indexed:
                definitions[owner_class] = {"module": module}
            result[symbol] = example(
                symbol, module, node.name, owner_class, owner["field"], values,
            )
    return result, definitions


def example(symbol, module, name, owner, field, values):
    if not values:
        raise ValueError(f"{symbol}: generated enum has no words")
    known = next(iter(values.values()))
    unknown = "__example_future_value__"
    if unknown in values.values():
        raise ValueError(f"{symbol}: choose a distinct example value for the unknown case")
    return {
        "module": module, "name": name, "owner": owner,
        "owner_name": owner.rpartition(".")[2], "field": field,
        "values": values, "known": known, "unknown": unknown,
        "known_literal": repr(known), "unknown_literal": repr(unknown),
        "diagram": symbol.replace(".", "-").replace("_", "-").lower(),
        "command": shlex.join(("python3", EXAMPLE, symbol, known, unknown)),
        "expected": f"{known}: known\n{unknown}: unknown",
    }


def declaration_words(package: Path, indexed: set[str]):
    result = {}
    definitions = {}
    for slug, engine_name in DOCUMENT_MODULES:
        module = f"bigip_control.document.{slug}"
        stub = package / "document" / f"{slug}.pyi"
        tree = ast.parse(stub.read_text(encoding="utf-8"), filename=str(stub))
        classes = [node for node in tree.body if isinstance(node, ast.ClassDef)]
        vocabulary = {
            node.name: values for node in classes if (values := enum_values(node)) is not None
        }
        owners = {name: set() for name in vocabulary}
        for node in classes:
            owner = f"{module}.{node.name}"
            for field, names in field_types(node).items():
                for name in names & vocabulary.keys():
                    owners[name].add((owner, field))
                    if owner not in indexed:
                        definitions[owner] = {"module": module}
        for name, fields in owners.items():
            symbol = f"{module}.{name}"
            if not fields:
                raise ValueError(f"{symbol}: generated enum has no document field")
            first, *alternatives = sorted(fields, key=lambda row: (row[0] not in indexed, row))
            owner, field = first
            result[symbol] = {
                **example(symbol, module, name, owner, field, vocabulary[name]),
                "engine": engine_name,
                "alternate_owners": [
                    {"owner": other, "field": attr} for other, attr in alternatives
                ],
            }
    return result, definitions


def stage(root: Path, sources: Path):
    model_generator = runpy.run_path(str(Path(__file__).with_name("native_observations.py")))
    indexed = model_generator["source_index"](sources)
    package = root / "bindings/python/python/bigip_control"
    inventory, model_definitions = model_words(package, indexed)
    declarations, definitions = declaration_words(package, indexed)
    model_generator["stage_index"](sources, model_definitions, {
        "filename": "model-owners", "title": "Typed management fields", "group": "management fields",
        "intro": "Find the Python model objects that own the documented management vocabulary.",
        "template": "class",
    })
    model_generator["stage_index"](sources, definitions, {
        "filename": "document-owners", "title": "Typed document fields", "group": "document fields",
        "intro": "Find the Python declarations that own the documented engine vocabulary.",
        "template": "class",
    })
    model_generator["stage_index"](sources, declarations, {
        "filename": "document-words", "title": "Engine document vocabulary", "group": "vocabulary",
        "intro": "Inspect the string values of typed fields in parsed engine documents.",
        "template": "catalogue-word",
    })
    reference = {
        "filename": "words", "title": "Generated model vocabulary", "group": "vocabulary",
        "intro": "Inspect the string values of an observed field.", "template": "catalogue-word",
    }
    model_generator["stage_index"](sources, inventory, reference)
    inventory.update(declarations)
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
