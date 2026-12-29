#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Makes a document schema of the catalogue from the published JSON Schema of an engine.

It keeps names, types, words, limits, defaults, units and links, and leaves out the
texts of the source. Standard error lists each field that still has the type `any`.
"""

import argparse
import json
import re
import sys
from hashlib import sha256
from pathlib import Path

IGNORED = {"title", "description", "$comment", "errorMessage"}
SCALARS = {"string": "text", "integer": "integer", "number": "number", "boolean": "flag"}
FORMATS = {
    "f5ip": "address",
    "date-time": "time",
    "uri": "url",
    "url": "url",
    "hostname": "hostname",
    "email": "email",
}
# The engine lists each member of these families, and its list can be older than BIG-IP.
FAMILIES = {"gtm/monitor": "gtm/monitor/*", "ltm/persistence": "ltm/persistence/*"}
FACTS = ("default", "conditional", "read_only")
UNKNOWN = {"type": "unknown"}
UNITS = [
    (r"\bper (second|minute)\b|\bpps\b|[kmg]bps", None),
    (r"\bmilliseconds?\b", "milliseconds"),
    (r"\bseconds?\b", "seconds"),
    (r"\bminutes?\b", "minutes"),
    (r"\bdays?\b", "days"),
    (r"\b(megabytes?|MB)\b", "megabytes"),
    (r"\b(kilobytes?|KB)\b", "kilobytes"),
    (r"\bbytes?\b", "bytes"),
]
LIMITS = {
    "minimum": "minimum",
    "maximum": "maximum",
    "minLength": "min_length",
    "maxLength": "max_length",
    "pattern": "pattern",
}


def post(schema):
    """The f5PostProcess blocks of a schema, as a list of (tag, data)."""
    found = schema.get("f5PostProcess") if isinstance(schema, dict) else None
    found = found if isinstance(found, list) else [found] if found else []
    return [(one.get("tag"), one.get("data")) for one in found]


def pointer_classes(data):
    """The classes that the data of a `pointer` allows, or an empty list for any class."""
    classes = set()

    def walk(value):
        if isinstance(value, dict):
            named = (value.get("properties") or {}).get("class")
            if isinstance(named, dict):
                classes.update(named.get("enum") or [])
                if isinstance(named.get("const"), str):
                    classes.add(named["const"])
            for key, inner in value.items():
                if key != "not":
                    walk(inner)
        elif isinstance(value, list):
            for inner in value:
                walk(inner)

    walk(data)
    return sorted(classes)


def native_kinds(data):
    """The kinds of BIG-IP that the data of a `bigComponent` names."""
    kinds = {one.split(None, 1)[1].replace(" ", "/") for one in data or [] if " " in one}
    return sorted({FAMILIES.get(kind.rsplit("/", 1)[0], FAMILIES.get(kind, kind)) for kind in kinds})


def unit(schema):
    """The unit that the text of a number names, when it names exactly one."""
    text = schema.get("description") or ""
    if re.search(UNITS[0][0], text):
        return None
    named = {
        name
        for words, name in UNITS[1:]
        if re.search(rf"(?:\(|\bin |\bnumber of |^)(?:the )?{words}", text, re.IGNORECASE)
    }
    return named.pop() if len(named) == 1 else None


class Importer:
    """Reads the definitions of one schema, and collects the classes that they need."""

    def __init__(self, definitions, prefix="#/definitions/"):
        self.definitions = definitions
        self.prefix = prefix
        self.classes = {}
        self.busy = set()
        self.sources = {}

    def target(self, schema):
        ref = schema.get("$ref")
        if not ref:
            return None
        name = ref.removeprefix(self.prefix)
        if name not in self.definitions:
            raise ValueError(f"unexpected reference {ref}")
        return name

    # Types

    def type_of(self, schema, name):
        """The type of a schema. `name` names the class of an object without a definition."""
        if not isinstance(schema, dict):
            return {"type": "any"}
        if set(schema) == {"bigip"}:
            schema = {"type": "object", "properties": schema}
        target = self.target(schema)
        if target:
            return self.defined(target)
        link = self.link(schema)
        if link:
            return link
        parts = self.parts(schema)
        if len(parts) > 1 or parts[0] is not schema:
            made = self.joined(schema, parts, name)
        else:
            made = self.plain(schema, name)
        if self.secret(schema) or self.ciphertext(made):
            made = {**made, "secret": True}
        return made

    def defined(self, name):
        schema = self.definitions[name]
        parts = schema.get("allOf", [])
        if set(schema) - IGNORED == {"allOf"} and len(parts) == 1 and "$ref" in parts[0]:
            return self.defined(self.target(parts[0]))
        if self.is_class(schema):
            self.add_class(name, schema)
            return {"type": "block", "class": name}
        if name in self.busy:
            return {"type": "any"}
        self.busy.add(name)
        try:
            return self.type_of(schema, name)
        finally:
            self.busy.discard(name)

    def is_class(self, schema):
        """Whether a definition is an object with fields, and not a pointer or a choice."""
        if self.link(schema) or len(self.parts(schema)) > 1:
            return False
        return any(self.fields_in(schema))

    def fields_in(self, schema, seen=(), deep=False):
        """The properties of a schema. `deep` also looks in its conditions."""
        if not isinstance(schema, dict):
            return
        yield from (schema.get("properties") or {}).items()
        target = self.target(schema)
        if target and target not in seen:
            yield from self.fields_in(self.definitions[target], (*seen, target), deep)
        for part in schema.get("allOf", []):
            if deep or "if" not in part or "properties" in part:
                yield from self.fields_in(part, seen, deep)
        for word in ("then", "else", "oneOf", "anyOf") if deep else ():
            part = schema.get(word) or []
            for one in part if isinstance(part, list) else [part]:
                yield from self.fields_in(one, seen, deep)

    def parts(self, schema):
        """The alternatives of a schema that hold a type, or the schema itself."""
        for word in ("oneOf", "anyOf"):
            typed = isinstance(schema.get("type"), str) and schema["type"] in SCALARS
            options = [
                one for one in schema.get(word, []) if self.has_type(one) or typed and "pattern" in one
            ]
            if options:
                return options
        if schema.get("if") is not None and not schema.get("properties"):
            tested = schema["if"].get("type") if isinstance(schema["if"], dict) else None
            options = [schema[word] for word in ("then", "else") if word in schema]
            if tested and isinstance(schema.get("then"), dict) and not self.has_type(schema["then"]):
                options[0] = {"type": tested, **schema["then"]}
            options = [one for one in options if self.has_type(one)]
            if options:
                return options
        both = [one for one in schema.get("allOf", []) if self.has_type(one)]
        if both and not schema.get("properties"):
            return both[:1] if len(both) == 1 else [both]
        return [schema]

    def has_type(self, schema):
        if not isinstance(schema, dict):
            return False
        if not schema:
            return False
        words = {"type", "$ref", "enum", "const", "properties", "oneOf", "anyOf", "allOf", "if"}
        return bool(words & set(schema)) and set(schema) - {"required"} - IGNORED != set()

    def joined(self, schema, parts, name):
        if isinstance(parts[0], list):
            return self.all_of(schema, parts[0], name)
        types = []
        objects = [part for part in parts if "$ref" not in part and self.is_object(part)]
        for part in parts:
            base = {k: v for k, v in schema.items() if k in ("type", "items", "format")}
            own = f"{name}_{objects.index(part) + 1}" if part in objects and len(objects) > 1 else name
            part = part if "$ref" in part else {**base, **part}
            one = self.type_of(part, own)
            if one not in types:
                types.append(one)
        return self.union(types)

    def all_of(self, schema, parts, name):
        """The type of parts that all apply: the first one that says what the value is."""
        if any(self.is_object(part) for part in parts):
            merged = {"type": "object", "allOf": parts}
            return self.inline(merged, name)
        types = [self.type_of({**part}, name) for part in parts]
        known = [one for one in types if one["type"] != "any"]
        base = self.plain(schema, name) if "type" in schema else None
        known = known or ([base] if base else [])
        if not known:
            return {"type": "any"}
        first = max(known, key=lambda one: len(one))
        for one in known:
            if one["type"] == first["type"]:
                first = {**one, **first}
        return first

    def is_object(self, part):
        target = self.target(part)
        return bool((self.definitions[target] if target else part).get("properties"))

    def union(self, types):
        flat = []
        for one in types:
            for each in one["of"] if one["type"] == "choice" else [one]:
                if each not in flat:
                    flat.append(each)
        anything = {"type": "map", "of": {"type": "any"}}
        if any(one["type"] in ("link", "block") for one in flat):
            flat = [one for one in flat if one != anything]
        texts = [one for one in flat if one["type"] == "text"]
        if len(texts) > 1:
            flat = [one for one in flat if one["type"] != "text"] + [join_texts(texts)]
        links = [one for one in flat if one["type"] == "link"]
        if len(links) > 1:
            flat = [one for one in flat if one["type"] != "link"] + [join_links(links)]
        if (
            len(flat) == 2
            and links
            and set(links[0]["by"]) <= {"path", "pointer"}
            and texts
            and "words" in texts[0]
        ):
            return {**links[0], "words": texts[0]["words"]}
        return flat[0] if len(flat) == 1 else {"type": "choice", "of": flat}

    def plain(self, schema, name):
        kinds = schema.get("type")
        if isinstance(kinds, list):
            simple = {
                key: one
                for key, one in schema.items()
                if key not in ("properties", "if", "then", "else", "allOf")
            }
            return self.union(
                [self.plain({**(schema if one == "object" else simple), "type": one}, name) for one in kinds]
            )
        words = schema.get("enum")
        if "const" in schema:
            return {**self.words([schema["const"]]), "constant": schema["const"]}
        if words is not None:
            return self.words(words)
        if kinds == "array" or "items" in schema:
            items = schema.get("items")
            if isinstance(items, list):
                items = {"anyOf": items}
            made = self.type_of(items, name)
            kinds = [
                kind for tag, data in post(schema) if tag == "bigComponent" for kind in native_kinds(data)
            ]
            if made["type"] == "link" and kinds:
                made = {**made, "kinds": sorted(kinds)}
            return {"type": "list", "of": made}
        if any(self.fields_in(schema)):
            return self.inline(schema, name)
        if kinds == "object" or kinds is None and "additionalProperties" in schema:
            more = schema.get("additionalProperties")
            more = (
                more
                if isinstance(more, dict)
                else next(iter((schema.get("patternProperties") or {}).values()), None)
            )
            return {"type": "map", "of": self.type_of(more, name) if more else {"type": "any"}}
        if kinds == "null":
            return {"type": "nothing"}
        if kinds not in SCALARS:
            return {"type": "any"}
        made = {"type": FORMATS.get(schema.get("format"), SCALARS[kinds])}
        if schema.get("format") == "f5bigip":
            made = {"type": "link", "by": ["path"]}
        if schema.get("format") == "f5pointer":
            made = {"type": "link", "by": ["pointer"]}
        for word, ours in LIMITS.items():
            if word in schema:
                made[ours] = schema[word]
        if made["type"] in ("integer", "number") and unit(schema):
            made["unit"] = unit(schema)
        return made

    def words(self, words):
        if words and all(isinstance(word, bool) for word in words):
            return {"type": "flag"}
        if all(isinstance(word, str) for word in words):
            return {"type": "text", "words": words}
        types = []
        text = [word for word in words if isinstance(word, str)]
        if text:
            types.append({"type": "text", "words": text})
        if any(isinstance(word, bool) for word in words):
            types.append({"type": "flag"})
        numbers = [w for w in words if isinstance(w, (int, float)) and not isinstance(w, bool)]
        if numbers:
            types.append({"type": "integer", "minimum": min(numbers), "maximum": max(numbers)})
        if None in words:
            types.append({"type": "nothing"})
        return self.union(types)

    def ciphertext(self, made):
        """Whether a type is an object that holds an encrypted value."""
        return "ciphertext" in self.classes.get(made.get("class"), {"properties": {}})["properties"]

    def secret(self, schema):
        """Whether the engine treats a value as a secret."""
        found = False

        def walk(value, depth):
            nonlocal found
            if depth > 3 or not isinstance(value, dict):
                return
            if any(tag in ("secret", "longSecret") for tag, _ in post(value)):
                found = True
            if (
                value.get("$ref") == f"{self.prefix}Secret"
                or value.get("format") == "password"
                or value.get("writeOnly")
            ):
                found = True
            for part in value.get("allOf", []):
                walk(part, depth + 1)

        walk(schema, 0)
        return found

    # Links

    def link(self, schema):
        """The link of a pointer: an object with `use`, `bigip` or `cm`, or a text."""
        by, classes, kinds, any_class = set(), set(), set(), False
        target = self.target(schema)
        if target:
            return None

        def walk(value, seen):
            nonlocal any_class
            if not isinstance(value, dict):
                return False
            for tag, data in post(value):
                if tag == "bigComponent":
                    kinds.update(native_kinds(data))
            ref = self.target(value)
            if ref and ref not in seen:
                return walk(self.definitions[ref], (*seen, ref))
            names = set(value.get("properties") or {})
            if not names and value.get("type", "object") != "object":
                return False
            if names - {"use", "bigip", "cm", "bigiq"}:
                return False
            for name, one in (value.get("properties") or {}).items():
                by.add(name)
                for tag, data in post(one):
                    if tag == "pointer":
                        found = pointer_classes(data)
                        classes.update(found)
                        any_class = any_class or not found
                    if tag == "bigComponent":
                        kinds.update(native_kinds(data))
            for word in ("allOf", "oneOf", "anyOf"):
                for one in value.get(word, []):
                    if self.has_type(one):
                        if not walk(one, seen):
                            return False
                    else:
                        kinds.update(
                            kind
                            for tag, data in post(one)
                            if tag == "bigComponent"
                            for kind in native_kinds(data)
                        )
            tested = value.get("if")
            if isinstance(tested, dict) and tested.get("type") == "string":
                if not any(tag == "pointer" for tag, _ in post(value.get("then"))):
                    return False
                by.add("pointer")
                for tag, data in post(value["then"]):
                    classes.update(pointer_classes(data) if tag == "pointer" else [])
            for word in ("then", "else"):
                if self.has_type(value.get(word)) and not walk(value[word], seen):
                    return False
            return True

        if walk(schema, ()) and by:
            made = {"type": "link", "by": sorted(by)}
        else:
            pointers = [data for tag, data in post(schema) if tag == "pointer"]
            if schema.get("type") != "string" or not pointers and not kinds:
                return None
            made = {"type": "link", "by": ["pointer" if pointers else "path"]}
            for data in pointers:
                classes.update(pointer_classes(data))
        if classes:
            made["classes"] = sorted(classes)
        if kinds:
            made["kinds"] = sorted(kinds)
        return made

    # Classes

    def inline(self, schema, name):
        parts = self.sources.setdefault(name, [])
        if schema not in parts:
            # Two parts of a schema can each give properties of the same block.
            parts.append(schema)
            self.classes.pop(name, None)
            self.add_class(name, schema if len(parts) == 1 else {"allOf": list(parts)})
        if name not in self.definitions and {"ciphertext", "reuseFrom"} <= set(
            self.classes[name]["properties"]
        ):
            made = self.classes.pop(name)
            name = "Secret_Value"
            if self.classes.setdefault(name, made) != made:
                raise ValueError("two forms of an encrypted value")
        return {"type": "block", "class": name}

    def add_class(self, name, schema):
        if name in self.classes:
            return
        made = {"properties": {}, "conditions": {}}
        self.classes[name] = made
        self.collect(made, schema, name, True, ())
        conditions = made.pop("conditions")
        if len(conditions) > 1:
            raise ValueError(f"{name} has variants for {', '.join(conditions)}")
        for field, words in conditions.items():
            variants = self.variants(name, words)
            made["variants"] = {"by": field, "of": variants}
            given = [
                {*one.get("properties", {}), *self.classes.get(one.get("class"), {}).get("properties", {})}
                for one in variants.values()
            ]
            selector = made["properties"].get(field, {})
            if set(variants) == set(selector.get("words", [])) and not selector.get("open"):
                for each in set.intersection(*given):
                    if untyped(made["properties"].get(each)):
                        del made["properties"][each]
        known = {field: one for field, one in made["properties"].items() if one != UNKNOWN}
        if required := sorted(set(made.pop("required", []))):
            made["required"] = required
        made["properties"] = dict(sorted(known.items()))

    def collect(self, made, schema, name, always, seen):
        """Adds the fields of a schema and of its parts. `always` is false in a condition."""
        if not isinstance(schema, dict):
            return
        target = self.target(schema)
        if target:
            if target not in seen:
                self.collect(made, self.definitions[target], name, always, (*seen, target))
            return
        for field, one in (schema.get("properties") or {}).items():
            self.add_field(made, field, one, name, always)
        if always:
            made.setdefault("required", []).extend(schema.get("required", []))
        aliases = [data for tag, data in post(schema) if tag == "aliases"]
        for one in aliases:
            made.setdefault("aliases", {}).update(one)
        for more in (schema.get("patternProperties") or {}).values():
            made.setdefault("others", self.entries(more, name))
        more = schema.get("additionalProperties")
        if more is False and "others" not in made:
            made["closed"] = True
        elif isinstance(more, dict) and "others" not in made:
            made["others"] = self.entries(more, name)
        for part in schema.get("allOf", []):
            self.collect(made, part, name, always, seen)
        for word in ("oneOf", "anyOf"):
            for part in schema.get(word, []):
                self.collect(made, part, name, False, seen)
        for field, part in (schema.get("dependencies") or {}).items():
            self.collect(made, part, name, False, seen)
            if isinstance(part, list) and field in made["properties"]:
                made["properties"][field]["conditional"] = True
        if "if" in schema and not self.variant(made, schema, always):
            for word in ("then", "else"):
                self.collect(made, schema.get(word), name, False, seen)

    def variant(self, made, schema, always):
        """A condition on the word of one property that adds the properties of another class."""
        field, words = self.tested(schema["if"])
        if not always or not field:
            return False
        others = [word for word in made["properties"].get(field, {}).get("words", []) if word not in words]
        found = False
        for applies, part in ((words, schema.get("then")), (others, schema.get("else"))):
            if isinstance(part, dict) and any(self.fields_in(part, deep=True)):
                for word in applies:
                    made["conditions"].setdefault(field, {}).setdefault(word, []).append(part)
                    found = True
        return found

    def tested(self, condition):
        """The property and the words of a condition, or nothing if it has another form."""
        if not isinstance(condition, dict):
            return None, []
        parts = [self.tested(one) for one in condition.get("anyOf", [])]
        if parts:
            fields = {field for field, _ in parts}
            words = [word for _, found in parts for word in found]
            return (fields.pop(), words) if len(fields) == 1 else (None, [])
        fields = condition.get("properties") or {}
        if len(fields) != 1:
            return None, []
        field, test = next(iter(fields.items()))
        words = test.get("enum") or [test.get("const")]
        return (field, words) if all(isinstance(word, str) for word in words) else (None, [])

    def variants(self, name, conditions):
        """A block for each word: a class that applies to it, and the properties beside it."""
        made = {}
        for word, parts in conditions.items():
            named = {self.target(part) for part in parts} - {None}
            if len(named) > 1:
                raise ValueError(f"{name} has two classes for {word}")
            block = {"type": "block"}
            for target in named:
                self.add_class(target, self.definitions[target])
                block["class"] = target
            own = [part for part in parts if not self.target(part)]
            if own:
                inner = f"{name}_{word.replace('-', '_')}"
                if inner in self.classes:
                    raise ValueError(f"two classes have the name {inner}")
                self.add_class(inner, own[0] if len(own) == 1 else {"allOf": own})
                block.update(self.classes.pop(inner))
            made[word] = block
        return made

    def entries(self, more, name):
        """The type of the entries that a user names. Their `class` selects one of our classes."""
        named = {}
        allowed = ((more.get("properties") or {}).get("class") or {}).get("enum") or []
        for part in [more, *(one for word in ("allOf", "oneOf", "anyOf") for one in more.get(word, []))]:
            target = self.target(part.get("then") or part)
            if not target or not self.is_class(self.definitions[target]):
                continue
            test = ((part.get("if") or {}).get("properties") or {}).get("class") or {}
            for word in test.get("enum") or [test.get("const", target)]:
                named[word] = target
        for word in allowed:
            if word not in named and word in self.definitions:
                named[word] = word
        if not named:
            return self.type_of(more, f"{name}_entry")
        for target in named.values():
            self.add_class(target, self.definitions[target])
        if len(named) == 1:
            return {"type": "block", "class": next(iter(named.values()))}
        return {"type": "block", "by": "class", "classes": dict(sorted(named.items()))}

    def add_field(self, made, field, schema, name, always):
        if not isinstance(schema, dict):
            return
        old = made["properties"].get(field)
        if schema and set(schema) <= {"default", "not", *LIMITS}:
            # A condition that changes only a default or a limit gives no type.
            made["properties"].setdefault(field, dict(UNKNOWN))
            return
        if old == UNKNOWN:
            del made["properties"][field]
        facts = {**self.type_of(schema, f"{name}_{field}")}
        if "default" in schema:
            facts["default"] = schema["default"]
        if schema.get("readOnly"):
            facts["read_only"] = True
        old = made["properties"].get(field)
        if old:
            facts = self.merge(old, facts)
        if not always and not (old and not old.get("conditional")):
            facts["conditional"] = True
        elif "conditional" in facts:
            del facts["conditional"]
        made["properties"][field] = facts

    def merge(self, old, new):
        extra = {k: v for k, v in {**new, **old}.items() if k in FACTS}
        if "default" in old and "default" in new and old["default"] != new["default"]:
            del extra["default"]
        old, new = without_facts(old), without_facts(new)
        if old["type"] == "any" or old == new:
            return {**new, **extra}
        if new["type"] == "any":
            return {**old, **extra}
        if old["type"] == new["type"] and old["type"] not in (
            "block",
            "text",
            "link",
            "list",
            "map",
            "choice",
        ):
            return {**{k: v for k, v in old.items() if new.get(k) == v}, **extra}
        return {**self.union([old, new]), **extra}


def without_facts(value):
    """The type alone, without the facts of the property that has it."""
    return {key: one for key, one in value.items() if key not in FACTS}


def join_texts(texts):
    """One text for a choice of texts. A text without words leaves the set open."""
    known = [word for one in texts for word in one.get("words", [])]
    made = {"type": "text"}
    if known:
        made["words"] = sorted(set(known))
        if any("words" not in one or one.get("open") for one in texts):
            made["open"] = True
    return made


def join_links(links):
    made = {"type": "link"}
    for word in ("by", "classes", "kinds"):
        if both := sorted({one for link in links for one in link.get(word, [])}):
            made[word] = both
    return made


def classes_in(value):
    """The names of the classes that a type needs."""
    if isinstance(value, list):
        return {name for one in value for name in classes_in(one)}
    if not isinstance(value, dict):
        return set()
    if value.get("type") == "block":
        if "class" in value:
            return {value["class"]}
        if "classes" in value:
            return set(value["classes"].values())
    return {name for key, one in value.items() if key != "default" for name in classes_in(one)}


def published(value):
    """The type in the form of the catalogue, where a link is a fact of a text or a block."""
    if isinstance(value, list):
        return [published(one) for one in value]
    if not isinstance(value, dict) or "type" not in value:
        return value
    value = {key: published(one) if key == "of" else one for key, one in value.items()}
    if value["type"] == "text" and "words" in value:
        closed = {} if value.pop("open", False) else {"closed": True}
        return {**value, "type": "word", **closed}
    if value["type"] == "address":
        return {"type": "address", "prefix": "optional", "route_domain": True, **value}
    if value["type"] != "link":
        return value
    facts = {key: one for key, one in value.items() if key not in ("type", "by", "classes", "kinds", "words")}
    forms = []
    for name, ways in (("text", {"path", "pointer"}), ("block", {"use", "bigip", "cm", "bigiq"})):
        if by := [one for one in value["by"] if one in ways]:
            target = {key: value[key] for key in ("classes", "kinds", "words") if key in value}
            forms.append({"type": name, "link": {"by": by, **target}})
    return {**(forms[0] if len(forms) == 1 else {"type": "choice", "of": forms}), **facts}


def needs(block):
    """The names of the classes that a block needs."""
    variants = block.get("variants", {}).get("of", {}).values()
    found = {one["class"] for one in variants if "class" in one}
    found |= classes_in(list(block.get("properties", {}).values())) | classes_in(block.get("others"))
    return found.union(*(needs(one) for one in variants))


def finished(block):
    """A block of the catalogue, with each type in its published form."""
    made = {"type": "block", **block}
    if "properties" in made:
        made["properties"] = {name: published(one) for name, one in made["properties"].items()}
    if "others" in made:
        made["others"] = published(made["others"])
    if "variants" in made:
        words = {word: finished(one) for word, one in made["variants"]["of"].items()}
        made["variants"] = {**made["variants"], "of": words}
    return made


def reachable(classes, root, also=()):
    """The names of the classes of a document, and of those that are kept beside it."""
    seen, todo = set(), classes_in(root) | set(also)
    while todo:
        name = todo.pop()
        seen.add(name)
        todo |= needs(classes[name]) - seen
    return seen


def untyped(value):
    """Whether a part of a type is `any`."""
    if isinstance(value, dict):
        return value.get("type") == "any" or any(untyped(value.get(key)) for key in ("of", "others"))
    return isinstance(value, list) and any(map(untyped, value))


def convert(document, engine, version, source, also=()):
    """The document schema for a JSON Schema."""
    if "definitions" in document:
        importer = Importer(document["definitions"])
    else:
        importer = Importer(document["components"]["schemas"], "#/components/schemas/")
    root = importer.type_of(document["root"], engine)
    for name in also:
        importer.defined(name)
    return {"document": engine, "version": version, **source, "root": root, "classes": importer.classes}


def review(made, reviewed):
    """Puts the reviewed facts in the schema. A fact that has no field is an error."""
    for name, a_class in reviewed.get("classes", {}).items():
        made["classes"][name] = {"properties": {}, **a_class}
    for name, facts in reviewed.get("properties", {}).items():
        a_class, _, field = name.partition(".")
        if field == "*":
            made["classes"][a_class]["others"] = facts["type"]
            continue
        targets = (
            [a_class]
            if a_class != "*"
            else [one for one in made["classes"] if field in made["classes"][one]["properties"]]
        )
        if not targets:
            raise ValueError(f"no field for the review of {name}")
        for one in targets:
            old = made["classes"][one]["properties"][field]
            new = facts.get("type") or with_kinds(old, facts.get("kinds", []))
            if new == old and "kinds" in facts:
                raise ValueError(f"the review of {name} changes nothing in {one}")
            keep = {key: old[key] for key in FACTS if key in old}
            made["classes"][one]["properties"][field] = {
                **new,
                **keep,
                **({"secret": True} if facts.get("secret") else {}),
            }


def with_kinds(value, kinds):
    """The type with the kinds in each link that has none."""
    if isinstance(value, list):
        return [with_kinds(one, kinds) for one in value]
    if not isinstance(value, dict):
        return value
    if value.get("type") == "link" and {"bigip", "path"} & set(value["by"]) and "kinds" not in value:
        return {**value, "kinds": kinds}
    return {key: with_kinds(one, kinds) if key == "of" else one for key, one in value.items()}


def values(path, block):
    """Each property of a block and of its variants, with its path."""
    for name, one in block.get("properties", {}).items():
        yield f"{path}.{name}", one
    if "others" in block:
        yield f"{path}.*", block["others"]
    for word, one in block.get("variants", {}).get("of", {}).items():
        yield from values(f"{path}[{word}]", one)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("schema", type=Path, help="the JSON Schema or the OpenAPI document, as JSON")
    parser.add_argument("--engine", required=True)
    parser.add_argument("--version", required=True, help="the version of the engine")
    parser.add_argument("--origin", required=True, help="the address of the file, with its commit")
    parser.add_argument("--license", default="Apache-2.0")
    parser.add_argument("--root", nargs="*", help="the definitions that are a whole document")
    parser.add_argument(
        "--more", action="append", default=[], metavar="CLASS=FILE", help="another whole document, as a class"
    )
    parser.add_argument(
        "--also", nargs="*", default=[], help="the definitions that are not in a document, such as a reply"
    )
    parser.add_argument("--review", type=Path, help="facts that the schema leaves out, as JSON")
    options = parser.parse_args()

    raw = options.schema.read_bytes()
    document = json.loads(raw)
    prefix = "#/components/schemas/" if "components" in document else "#/definitions/"
    if "components" not in document:
        document.setdefault("definitions", {})
    definitions = document["definitions"] if "definitions" in document else document["components"]["schemas"]
    if options.root:
        root = [{"$ref": prefix + name} for name in options.root]
    else:
        root = [{key: one for key, one in document.items() if key != "definitions"}]
    for more in options.more:
        name, _, path = more.partition("=")
        read = json.loads(Path(path).read_bytes())
        definitions[name] = {key: one for key, one in read.items() if key != "definitions"}
        definitions.update(
            {key: one for key, one in read.get("definitions", {}).items() if key not in definitions}
        )
        root.append({"$ref": prefix + name})
    document["root"] = {"oneOf": root} if len(root) > 1 else root[0]
    source = {
        "source": options.origin,
        "sha256": sha256(raw).hexdigest(),
        "license": options.license,
    }
    made = convert(document, options.engine, options.version, source, options.also)
    if options.review:
        review(made, json.loads(options.review.read_bytes()))
    used = sorted(reachable(made["classes"], made["root"], options.also))
    made["classes"] = {name: finished(made["classes"][name]) for name in used}
    json.dump(made, sys.stdout, indent=1, ensure_ascii=False)
    print()
    fields = [found for name, one in made["classes"].items() for found in values(name, one)]
    open_fields = [name for name, one in fields if untyped(one)]
    print(
        f"{len(made['classes'])} classes, {len(fields)} fields, {len(open_fields)} not typed", file=sys.stderr
    )
    print(*open_fields, sep="\n", file=sys.stderr)


if __name__ == "__main__":
    main()
