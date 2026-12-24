#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Write the types of the Declarative Onboarding document into the catalogue.

usage: collect-document-schema.py CHECKOUT [--check]
CHECKOUT is a clone of https://github.com/F5Networks/f5-declarative-onboarding,
which F5 publishes under the Apache License 2.0. The output has names, types and
limits, and none of the text of F5. The three values that the schema calls a
number are whole numbers. The links, the units and the secrets come from the
reviewed file catalogue/documents/do.toml.
"""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
REVIEWED = ROOT / "catalogue/documents/do.toml"
OUTPUT = ROOT / "catalogue/documents/do.json"

# Each class of the document is in one of these. The others are its envelopes.
ENVELOPES = {"do", "base", "remote", "definitions"}
POINTER = "json-pointer"
REPOSITORY = "https://github.com/F5Networks/f5-declarative-onboarding"
FORMATS = {
    frozenset(): {},
    frozenset({"f5base64"}): {"type": "base64"},
    frozenset({"f5ip"}): {"type": "address", "prefix": "optional", "route_domain": True},
    frozenset({"f5label"}): {},
    frozenset({"f5remark"}): {},
    frozenset({"hostname"}): {"type": "hostname"},
    frozenset({"hostname", "ipv4", "ipv6"}): {"type": "host"},
    frozenset({"ipWithOptionalPrefix"}): {"type": "address", "prefix": "optional"},
    frozenset({"ipWithRequiredPrefix"}): {"type": "address", "prefix": "required"},
    frozenset({"ipv4", "ipv6"}): {"type": "address"},
    frozenset({"uri"}): {"type": "url"},
}
LENGTHS = {"minLength": "min_length", "maxLength": "max_length"}


class Schemas:
    def __init__(self, folder):
        self.digest = hashlib.sha256()
        for path in sorted(folder.glob("*.schema.json")):
            self.digest.update(path.read_bytes())
        self.documents = {
            path.name: json.loads(path.read_text())
            for path in sorted(folder.glob("*.schema.json"))
        }

    def resolve(self, reference, base):
        name, _, pointer = reference.partition("#")
        name = name.rsplit("/", 1)[-1] or base
        node = self.documents[name]
        for step in filter(None, pointer.split("/")):
            node = node[step]
        return node, name

    def parts(self, node, base, given, certain=True, seen=()):
        """Every schema that can apply to one value: the schema, its document,
        and whether it always applies. `given` has the word of a property that
        selects a variant."""
        if not isinstance(node, dict) or conflicts(node, given):
            return
        yield node, base, certain
        reference = node.get("$ref")
        if reference and reference not in seen:
            target = self.resolve(reference, base)
            yield from self.parts(*target, given, certain, (*seen, reference))
        for part in node.get("allOf", ()):
            yield from self.parts(part, base, given, certain, seen)
        for key in ("oneOf", "anyOf"):
            branches = [part for part in node.get(key, ()) if self.fits(part, base, given)]
            for part in branches:
                yield from self.parts(part, base, given, certain and len(branches) == 1, seen)
        holds = decide(node.get("if"), given)
        for key, applies in (("then", holds), ("else", None if holds is None else not holds)):
            if applies is not False:
                yield from self.parts(node.get(key), base, given, certain and bool(applies), seen)

    def fits(self, node, base, given):
        """Whether a branch permits the word that selects the variant."""
        while "$ref" in node:
            node, base = self.resolve(node["$ref"], base)
        return not conflicts(node, given)

    def required(self, node, base, given):
        """The properties that a value always has."""
        found = {name for part, _, certain in self.parts(node, base, given) if certain
                 for name in part.get("required", ())}
        for part, home, certain in list(self.parts(node, base, given)):
            sides = [part[key] for key in ("then", "else") if key in part]
            groups = [part.get("oneOf", ()), part.get("anyOf", ()), sides if len(sides) > 1 else ()]
            for group in groups:
                branches = [branch for branch in group if self.fits(branch, home, given)]
                if certain and len(branches) > 1:
                    found |= set.intersection(*(self.required(b, home, given) for b in branches))
        return found

    def classes(self):
        for name, document in self.documents.items():
            if name.partition(".")[0] in ENVELOPES:
                continue
            for part in document.get("allOf", [document]):
                rule = part["if"]["properties"]["class"]
                for title in rule.get("enum", [rule.get("const")]):
                    yield title, (part["then"], name)

    def shape(self, nodes, given=None):
        """The type of one value from each schema that can apply to it."""
        given = given or {}
        found = [part for node, base in nodes for part in self.parts(node, base, given)]
        types, formats, words = set(), set(), []
        properties, items, entries, facts = {}, [], [], {}
        for node, base, _ in found:
            named = node.get("type", [])
            types.update(named if isinstance(named, list) else [named])
            formats.update([node["format"]] if "format" in node else [])
            words += [word for word in node.get("enum", [node.get("const")])
                      if word is not None and word not in words]
            for name, value in node.get("properties", {}).items():
                properties.setdefault(name, []).append((value, base))
            item = node.get("items", [])
            items += [(value, base) for value in (item if isinstance(item, list) else [item])]
            others = [*node.get("patternProperties", {}).values(), node.get("additionalProperties")]
            entries += [(value, base) for value in others if isinstance(value, dict)]
            if "default" in node and not isinstance(node["default"], (dict, list)):
                facts.setdefault("default", node["default"])
            if node.get("readOnly"):
                facts["read_only"] = True
        choices = []
        has_class = properties.pop("class", None)
        if properties or has_class:
            choices.append(self.block(nodes, properties, entries, given))
        elif entries:
            choices.append({"type": "map", "of": self.shape(entries)})
        if items:
            choices.append({"type": "list", "of": self.shape(items)})
        choices += self.scalars(types, formats, words, found, bool(choices))
        if len(choices) > 1:
            return {"type": "choice", "of": choices, **facts}
        return {**(choices[0] if choices else {"type": "any"}), **facts}

    def block(self, nodes, properties, entries, given):
        shapes = {name: self.shape(value) for name, value in properties.items()}
        result = {"type": "block", "properties": shapes}
        needed = set().union(*(self.required(*node, given) for node in nodes)) - {"class"}
        if needed:
            result["required"] = sorted(needed)
        if entries:
            result["others"] = self.shape(entries)
        elif self.refuses_others(nodes, given):
            result["closed"] = True
        return result if given else self.split(result, nodes)

    def refuses_others(self, nodes, given):
        return any(node.get("additionalProperties") is False and certain
                   for part in nodes for node, _, certain in self.parts(*part, given))

    def split(self, block, nodes):
        """Moves the properties that depend on the word of one property into a
        block for each word. The block itself keeps what every word has."""
        for by, shape in block["properties"].items():
            if by not in block.get("required", ()) or len(shape.get("words", ())) < 2:
                continue
            parts = {word: self.shape(nodes, {by: word}) for word in shape["words"]}
            first, *others = parts.values()
            shared = {name: value for name, value in first["properties"].items()
                      if all(other["properties"].get(name) == value for other in others)}
            of = {}
            for word, part in parts.items():
                own = {name: value for name, value in part["properties"].items()
                       if name != by and name not in shared}
                needed = sorted(set(part.get("required", ())) - set(block["required"]))
                of[word] = {"type": "block", "properties": own, **({"required": needed} if needed else {})}
            if any(part["properties"] or "required" in part for part in of.values()):
                kept = {name: shared.get(name, value) for name, value in block["properties"].items()
                        if name == by or name in shared}
                closed = {"closed": True} if all("closed" in part for part in parts.values()) else {}
                return {**block, "properties": kept, **closed, "variants": {"by": by, "of": of}}
        return block

    @staticmethod
    def scalars(types, formats, words, found, has_parts):
        texts = [word for word in words if isinstance(word, str)]
        # A block or a list without a type gives no scalar.
        if not types and has_parts and not texts:
            return
        if {"integer", "number"} & types:
            limits = {}
            for node, *_ in found:
                for key in ("minimum", "maximum"):
                    if key in node:
                        limits.setdefault(key, node[key])
            yield {"type": "integer", **limits}
        if "boolean" in types:
            yield {"type": "flag"}
        if texts:
            # A branch with only a pattern permits other texts too.
            free = any("pattern" in node and not {"enum", "const"} & set(node) for node, *_ in found)
            yield {"type": "word", "words": texts, **({} if free else {"closed": True})}
        if formats or ("string" in types and not texts):
            form = FORMATS[frozenset(formats - {POINTER})]
            limits = {name: node[key] for node, *_ in found for key, name in LENGTHS.items() if key in node}
            yield {"type": "text", **form, **limits}


def permitted(rule):
    """The words that a rule for one property permits, or None for any word."""
    if "const" in rule:
        return {rule["const"]}
    if "enum" in rule:
        return set(rule["enum"])
    branches = [permitted(branch) for branch in rule.get("anyOf", rule.get("oneOf", ()))]
    return set().union(*branches) if branches and None not in branches else None


def conflicts(node, given):
    """Whether a schema excludes the word that selects a variant."""
    for name, word in given.items():
        words = permitted(node.get("properties", {}).get(name, {}))
        if words is not None and word not in words:
            return True
    return False


def decide(condition, given):
    """True or false if only the given word decides the condition, else None."""
    if condition is None or not given:
        return None
    rules = condition.get("properties", {})
    if set(condition) - {"required", "properties"} or set(rules) != set(given):
        return None
    if set(condition.get("required", ())) - set(given) or None in map(permitted, rules.values()):
        return None
    return not conflicts(condition, given)


def with_class(name, block):
    """The word that names the class is a property as each other."""
    word = {"type": "word", "words": [name], "constant": name, "closed": True}
    needed = sorted(["class", *block.get("required", ())])
    return {**block, "properties": {"class": word, **block["properties"]}, "required": needed}


def walk(path, shape, classes=None):
    """Each value with its path, such as `VLAN.interfaces[].name`. With the
    classes, it goes on into a block that has a name."""
    yield path, shape
    if classes and "class" in shape:
        yield from list(walk(path, classes[shape["class"]], classes))[1:]
    for name, value in shape.get("properties", {}).items():
        yield from walk(f"{path}.{name}", value, classes)
    if "others" in shape:
        yield from walk(f"{path}.*", shape["others"], classes)
    # A property of a variant has the same path as one of the block.
    for variant in shape.get("variants", {"of": {}})["of"].values():
        yield from list(walk(path, variant, classes))[1:]
    kind, inner = shape["type"], shape.get("of")
    if kind == "choice":
        for value in inner:
            suffix = {"list": "[]", "map": ".*"}.get(value["type"])
            if suffix:
                yield from walk(path + suffix, value["of"], classes)
            else:
                yield from list(walk(path, value, classes))[1:]
    elif kind in ("list", "map"):
        yield from walk(path + {"list": "[]", "map": ".*"}[kind], inner, classes)


def review(classes, reviewed):
    """Adds the links, the units and the secrets. Each path must exist."""
    found = {}
    for name, shape in classes.items():
        for path, value in walk(name, shape):
            found.setdefault(path, []).append(value)

    def values(path):
        if path not in found:
            raise SystemExit(f"{REVIEWED.name}: the schema has no {path}")
        return found[path]

    for link in reviewed["link"]:
        known = [name for name in link.get("classes", []) if name not in classes]
        if known:
            raise SystemExit(f"{REVIEWED.name}: the schema has no class {', '.join(known)}")
        target = {key: value for key, value in link.items() if key != "paths"}
        for path in link["paths"]:
            for value in values(path):
                value["link"] = target
    for unit, paths in reviewed["units"].items():
        for path in paths:
            for value in values(path):
                value["unit"] = unit
    for path in reviewed["secrets"]["paths"]:
        for value in values(path):
            value["secret"] = True
    for name in reviewed["secrets"].get("names", ()):
        classes[name]["secret_name"] = True
    # Last, because a named block has the facts of its values.
    for block in reviewed.get("block", ()):
        shapes = [shape for path in block["paths"] for shape in values(path)]
        # The schema refuses other names in some of the places only.
        if not all(shape.get("closed") for shape in shapes):
            for shape in shapes:
                shape.pop("closed", None)
        if any(shape != shapes[0] for shape in shapes):
            raise SystemExit(f"{REVIEWED.name}: the blocks of {block['name']} differ")
        if block["name"] in classes:
            raise SystemExit(f"{REVIEWED.name}: {block['name']} is a class of the schema")
        classes[block["name"]] = dict(shapes[0])
        for shape in shapes:
            shape.clear()
            shape.update({"type": "block", "class": block["name"]})


def catalogue(checkout, reviewed):
    schemas = Schemas(checkout / "src/schema/latest")
    base = schemas.documents["base.schema.json"]
    classes = {name: with_class(name, schemas.shape([node])) for name, node in schemas.classes()}
    settings = json.loads((checkout / "src/lib/configItems.json").read_text())
    for item in settings:
        if item.get("nameless") and item.get("schemaClass") in classes:
            classes[item["schemaClass"]]["single"] = True
    objects = {name: name for name in sorted(classes)}
    # The schema of the tenant joins every class, so it has no type of its own.
    tenant = dict(base["properties"]["Common"], additionalProperties=False)
    classes["Tenant"] = with_class("Tenant", schemas.shape([(tenant, "base.schema.json")]))
    classes["Tenant"].pop("closed", None)
    classes["Tenant"]["others"] = {"type": "block", "by": "class", "classes": objects}
    device = {name: value for name, value in base["properties"].items() if name != "Common"}
    classes["Device"] = with_class(
        "Device", schemas.shape([(dict(base, properties=device), "base.schema.json")])
    )
    classes["Device"]["properties"]["Common"] = {"type": "block", "class": "Tenant"}
    # The envelope that sends a declaration to another device.
    remote = schemas.documents["remote.schema.json"]
    sent = {name: value for name, value in remote["properties"].items() if name != "declaration"}
    classes["DO"] = with_class("DO", schemas.shape([(dict(remote, properties=sent), "remote.schema.json")]))
    classes["DO"]["properties"]["declaration"] = {"type": "block", "class": "Device"}
    review(classes, reviewed)
    version = base["properties"]["schemaVersion"]["enum"][0]
    commit = subprocess.run(
        ["git", "-C", str(checkout), "rev-parse", "HEAD"],
        check=True, capture_output=True, text=True,
    ).stdout.strip()
    return {
        "document": "do",
        "version": version,
        "source": f"{REPOSITORY}/tree/{commit}/src/schema/latest",
        "sha256": schemas.digest.hexdigest(),
        "license": "Apache-2.0",
        "root": {"type": "choice", "of": [
            {"type": "block", "class": "Device"}, {"type": "block", "class": "DO"},
        ]},
        "coerces": True,
        "names": reviewed["names"],
        "classes": dict(sorted(classes.items())),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--check", action="store_true", help="fail if the output is not current")
    arguments = parser.parse_args()
    reviewed = tomllib.loads(REVIEWED.read_text())
    text = json.dumps(catalogue(arguments.checkout, reviewed), indent=1) + "\n"
    if not arguments.check:
        OUTPUT.write_text(text)
    elif OUTPUT.read_text() != text:
        sys.exit(f"{OUTPUT} is not current")


if __name__ == "__main__":
    main()
