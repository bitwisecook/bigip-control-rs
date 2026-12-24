#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Write the types of the Declarative Onboarding document into the catalogue.

usage: collect-document-schema.py CHECKOUT [--check]
CHECKOUT is a clone of https://github.com/F5Networks/f5-declarative-onboarding,
which F5 publishes under the Apache License 2.0. The output has names, types and
limits, and none of the text of F5. The three values that the schema calls a
number are whole numbers. The links, the units and the secrets come from the
reviewed file catalogue/documents/do.toml. The native object of each class and
the native field of each property come from src/lib/configItems.json, with which
DO reads the device, and from the same reviewed file for what DO has only in code.
"""

import argparse
import hashlib
import json
from pathlib import Path
import re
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
ITEMS = "src/lib/configItems.json"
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


def relative(block):
    """Takes the native field from a block that gets a name. The fields of its
    properties then start with `/`, so one block has the fields of each place."""
    place = block.pop("field", None)
    if place is None:
        return {}
    for _, shape in walk("", block):
        if str(shape.get("field", "")).startswith(f"{place}/"):
            shape["field"] = shape["field"].removeprefix(place)
    return {"field": place}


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
        places = [relative(shape) for shape in shapes]
        # The schema refuses other names in some of the places only.
        if not all(shape.get("closed") for shape in shapes):
            for shape in shapes:
                shape.pop("closed", None)
        if any(shape != shapes[0] for shape in shapes):
            raise SystemExit(f"{REVIEWED.name}: the blocks of {block['name']} differ")
        if block["name"] in classes:
            raise SystemExit(f"{REVIEWED.name}: {block['name']} is a class of the schema")
        classes[block["name"]] = dict(shapes[0])
        for shape, place in zip(shapes, places):
            shape.clear()
            shape.update({"type": "block", "class": block["name"], **place})


def kebab(name):
    """The native name of a property of REST: `l3L4Errors` is `l3-l4-errors`."""
    return re.sub(r"(?<!^)([A-Z])", r"-\1", name).lower()


def members(shape):
    """Each block that one value can have: its own, those of its variants, and
    those of the entries of a list."""
    if shape["type"] == "block":
        yield shape
        for variant in shape.get("variants", {"of": {}})["of"].values():
            yield variant
    elif shape["type"] == "list":
        yield from members(shape["of"])
    elif shape["type"] == "choice":
        for part in shape["of"]:
            yield from members(part)


def find(blocks, path):
    """The shapes of the property at a path such as `authentication.password`."""
    first, _, rest = path.partition(".")
    found = [block["properties"][first] for block in blocks if first in block["properties"]]
    return find([inner for shape in found for inner in members(shape)], rest) if rest else found


def kind_of(item, reviewed):
    """The native kind of an entry of F5, or None."""
    kind = item.get("path", "").removeprefix("/tm/").partition("/~")[0]
    return None if kind in reviewed["unknown"] else reviewed["kinds"].get(kind, kind)


class Fields:
    """Gives each property its native field, from the rows of F5."""

    def __init__(self, classes, reviewed):
        self.classes = classes
        self.ignored = {(row["class"], name) for row in reviewed["ignore"] for name in row["ids"]}
        self.reviewed = reviewed
        self.used = set()

    def add(self, item):
        title, kind = item["schemaClass"], kind_of(item, self.reviewed)
        if not kind or title not in self.classes:
            return
        merge = item.get("schemaMerge", {})
        blocks = list(members(self.classes[title]))
        specific = merge.get("specificTo")
        if specific:
            variants = self.classes[title]["variants"]
            assert variants["by"] == specific["property"]
            blocks = [self.classes[title], variants["of"][specific["value"]]]
        if merge.get("path"):
            blocks = [inner for shape in find(blocks, ".".join(merge["path"])) for inner in members(shape)]
        self.rows(title, item["properties"], blocks, f"{kind}#", item.get("references", {}))
        # A word of the document that is another word on the device.
        names = {row["id"]: row.get("newId", row["id"]) for row in item["properties"]}
        for row in (item.get("declaration") or {}).get("properties", ()):
            for shape in find(blocks, names[row["id"]]) if "replaceIfValue" in row else ():
                shape["as"] = {row["newValue"]: row["replaceIfValue"]}

    def rows(self, title, rows, blocks, prefix, references):
        for row in (row for row in rows if row["id"] != "class"):
            name = row.get("dereferenceId", row.get("newId", row["id"]))
            native = prefix + kebab(row["id"].removesuffix("Reference"))
            shapes = find(blocks, name)
            if not shapes:
                if (title, row["id"]) not in self.ignored:
                    raise SystemExit(f"{REVIEWED.name}: {title} has no property for {row['id']}")
                self.used.add((title, row["id"]))
                continue
            inner = [block for shape in shapes for block in members(shape)]
            if "dereferenceId" in row:
                # The entries of the list are objects of their own kind.
                entries = f"{native.replace('#', '/')}#"
                self.rows(title, references[row["id"]], inner, entries, {})
                self.fill(inner, entries)
            elif "transform" in row and inner:
                self.rows(title, row["transform"], inner, f"{native}/", {})
            elif "transformBooleanOrStringToObject" in row:
                (part,) = row["transform"]
                native = f"{native}/{kebab(part['id'])}"
                row = {**row, **part}
            for shape in shapes:
                self.set(shape, native, row)

    def set(self, shape, native, row):
        if shape.get("field", native) != native:
            known = shape["field"] if isinstance(shape["field"], list) else [shape["field"]]
            native = sorted({*known, native})
        shape["field"] = native
        if shape["type"] == "flag" and isinstance(row.get("truth"), str):
            shape["flag"] = [row["truth"], row["falsehood"]]
        if isinstance(native, str):
            self.fill(members(shape), f"{native}/")

    def fill(self, blocks, prefix):
        """F5 names only the block, so its properties have the native names."""
        for block in blocks:
            for name, shape in block["properties"].items():
                if "field" not in shape and name not in self.reviewed["unmapped"]["names"]:
                    self.set(shape, prefix + kebab(name), {})


def objects(items, classes, reviewed):
    """The native objects of each class, the main one first."""
    by_hand = {}
    for row in reviewed["object"]:
        facts = {key: value for key, value in row.items() if key not in ("class", "word")}
        by_hand.setdefault((row["class"], row.get("word"), row["kind"]), []).append(facts)
    found = {}
    for item in items:
        title, kind = item["schemaClass"], kind_of(item, reviewed)
        if not kind or title not in classes:
            continue
        merge = item.get("schemaMerge", {})
        word = merge.get("specificTo", {}).get("value")
        name = "device" if "{{deviceName}}" in item["path"] else "only" if item.get("nameless") else "key"
        facts = {"kind": kind, "name": name}
        if merge.get("path"):
            facts["at"] = ".".join(merge["path"])
        found.setdefault((title, word), []).extend(by_hand.pop((title, word, kind), [facts]))
    for (title, word, _), rows in by_hand.items():
        found.setdefault((title, word), []).extend(rows)
    for (title, word), rows in found.items():
        shape = classes[title]
        if word:
            # A variant has its own list, which also has the objects of the class.
            shape = shape["variants"]["of"][word]
            rows = found.get((title, None), []) + rows
        shape["objects"] = rows


def native(items, classes, reviewed):
    fields = Fields(classes, reviewed)
    for item in items:
        fields.add(item)
    if fields.ignored - fields.used:
        raise SystemExit(f"{REVIEWED.name}: F5 has no row for {sorted(fields.ignored - fields.used)}")
    values = {}
    for title, shape in classes.items():
        for path, value in walk(title, shape):
            values.setdefault(path, []).append(value)
    for row in reviewed["field"]:
        for path in row["paths"]:
            if path not in values:
                raise SystemExit(f"{REVIEWED.name}: the schema has no {path}")
            for value in values[path]:
                for key in ("field", "flag", "as", "packed", "join", "divide", "cut"):
                    if key in row:
                        value[key] = row[key]
                if "none" in row:
                    value.pop("field", None)
    objects(items, classes, reviewed)
    reasons = {path for row in reviewed["field"] if "none" in row for path in row["paths"]}
    reasons |= {path for path in values if path.rpartition(".")[2] in reviewed["unmapped"]["names"]}
    open_paths = sorted(
        path for path, shapes in values.items()
        if path.rpartition(".")[2] not in ("class", "*") and "." in path and not path.endswith("[]")
        and path.partition(".")[0] not in reviewed["unmapped"]["classes"]
        and path not in reasons and not all("field" in shape for shape in shapes)
    )
    if open_paths:
        raise SystemExit(f"{REVIEWED.name}: no native field and no reason: {', '.join(open_paths)}")


def catalogue(checkout, reviewed):
    schemas = Schemas(checkout / "src/schema/latest")
    base = schemas.documents["base.schema.json"]
    classes = {name: with_class(name, schemas.shape([node])) for name, node in schemas.classes()}
    source = (checkout / ITEMS).read_bytes()
    items = json.loads(source)
    for item in items:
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
    native(items, classes, reviewed["native"])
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
        "native": {
            "source": f"{REPOSITORY}/blob/{commit}/{ITEMS}",
            "sha256": hashlib.sha256(source).hexdigest(),
            "license": "Apache-2.0",
        },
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
