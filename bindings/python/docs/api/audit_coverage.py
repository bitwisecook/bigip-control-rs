# SPDX-License-Identifier: MIT

"""Account for public Python APIs and their reviewed native documentation."""

from __future__ import annotations

import argparse
import ast
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from html.parser import HTMLParser
from importlib import import_module
from importlib.util import resolve_name
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tomllib
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree

HERE = Path(__file__).resolve().parent
PACKAGE = HERE.parents[1] / "python" / "bigip_control"
ROOT = HERE.parents[3]
DECLARATION = (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)


def module_name(path):
    parts = path.relative_to(PACKAGE).with_suffix("").parts
    if parts[-1] == "__init__":
        parts = parts[:-1]
    return ".".join(("bigip_control", *parts))


def assigned_names(node):
    if isinstance(node, ast.Assign):
        return [target.id for target in node.targets if isinstance(target, ast.Name)]
    if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
        return [node.target.id]
    return []


def read_public(tree):
    for node in tree.body:
        if "__all__" in assigned_names(node):
            names = ast.literal_eval(node.value)
            return set(names)
    return {
        name for node in tree.body
        for name in ([node.name] if isinstance(node, DECLARATION) else assigned_names(node))
        if not name.startswith("_")
    }


def declarations(tree):
    return {node.name: node for node in tree.body if isinstance(node, DECLARATION)}


def imports(module, path, tree):
    package = module if path.stem == "__init__" else module.rpartition(".")[0]
    references = {}
    for node in tree.body:
        if not isinstance(node, ast.ImportFrom):
            continue
        target = resolve_name("." * node.level + (node.module or ""), package)
        if target != "bigip_control" and not target.startswith("bigip_control."):
            continue
        for item in node.names:
            references[item.asname or item.name] = (target, item.name)
    return references


def declaration_source(module, name, lookups):
    visited = set()
    while (module, name) not in visited and module in lookups:
        visited.add((module, name))
        path, nodes, references = lookups[module]
        if node := nodes.get(name):
            return path, node
        if name not in references:
            return None
        module, name = references[name]
    return None


def discover():
    entries = {}
    for path in sorted(PACKAGE.rglob("*.py*")):
        if path.suffix not in {".py", ".pyi"}:
            continue
        tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
        entries.setdefault(module_name(path), {})[path.suffix] = (path, tree)

    lookups = {}
    for module, sources in entries.items():
        path, tree = sources.get(".pyi", sources.get(".py"))
        references = {}
        for source_path, source_tree in sources.values():
            references.update(imports(module, source_path, source_tree))
        lookups[module] = path, declarations(tree), references

    inventory = {}
    for module, sources in entries.items():
        if any(part.startswith("_") for part in module.split(".")):
            continue
        path, tree = sources.get(".pyi", sources.get(".py"))
        if ".py" in sources:
            runtime_path, runtime = sources[".py"]
            runtime_exports = {name for node in runtime.body for name in assigned_names(node)}
            exported = read_public(runtime) if "__all__" in runtime_exports else read_public(tree)
        else:
            runtime_path, exported = path, read_public(tree)
        generated = "Do not edit." in "\n".join(runtime_path.read_text(encoding="utf-8").splitlines()[:8])
        for name in sorted(exported):
            ident = f"{module}.{name}"
            source, node = declaration_source(module, name, lookups) or (path, None)
            members = {}
            if isinstance(node, ast.ClassDef):
                for member in node.body:
                    if isinstance(member, DECLARATION) and not member.name.startswith("_"):
                        member_kind = "awaitable" if isinstance(member, ast.AsyncFunctionDef) else "member"
                        members[member.name] = member_kind
                    for field in assigned_names(member):
                        if not field.startswith("_"):
                            members[field] = "field"
            inventory[ident] = {
                "module": module,
                "source": str(source.relative_to(PACKAGE.parent)),
                "generated": generated,
                "members": members,
            }
    return inventory


def indexed():
    return set(re.findall(r"^   (bigip_control\.[\w.]+)\s*$",
                          (HERE / "index.rst").read_text(encoding="utf-8"), re.M))


def family_for(declaration, review):
    if review:
        return review["family"]
    module = declaration["module"]
    if declaration["generated"] or module.startswith("bigip_control.model.") and module not in {
        "bigip_control.model.addresses", "bigip_control.model.objects",
    }:
        return module
    return "facade" if module == "bigip_control" else module.removeprefix("bigip_control.")


def report(include_runtime=False):
    pages = indexed()
    projections = {}
    edits = {}
    if include_runtime:
        observation_generator = runpy.run_path(str(HERE / "native_observations.py"))
        reviews = observation_generator["reviewed_projections"](HERE / "coverage.toml")
        projections = observation_generator["observations"](pages, reviews)
        pages.update(projections)
        edit_generator = runpy.run_path(str(HERE / "native_edits.py"))
        edits = edit_generator["edits"](pages)
        pages.update(edits)
    word_generator = runpy.run_path(str(HERE / "native_words.py"))
    generated_words, model_definitions = word_generator["model_words"](PACKAGE, pages)
    declaration_words, document_definitions = word_generator["declaration_words"](PACKAGE, pages)
    generated_words.update(declaration_words)
    pages.update(model_definitions)
    pages.update(document_definitions)
    pages.update(generated_words)
    inventory = discover()
    for page in pages - inventory.keys():
        inventory[page] = {
            "module": page.rpartition(".")[0], "source": "native index",
            "generated": False, "members": {},
        }
    manifest = tomllib.loads((HERE / "coverage.toml").read_text(encoding="utf-8"))
    references = tomllib.loads((HERE / "reference-links.toml").read_text(encoding="utf-8"))
    diagrams = references.get("diagram_sources", {})
    curated = manifest["entities"]
    aliases = manifest.get("aliases", {})
    implementation = manifest.get("implementation", {})
    unknown = (curated.keys() | aliases.keys() | implementation.keys()) - inventory.keys()
    if unknown:
        raise ValueError(f"Unknown public entities in coverage.toml: {sorted(unknown)}")

    counts = {}
    for entity, item in sorted(inventory.items()):
        review = curated.get(entity)
        word = generated_words.get(entity)
        family = family_for(item, review)
        if word:
            family = "generated-document-words" if word.get("engine") else "generated-model-words"
        item["family"] = family
        item["indexed"] = entity in pages
        item["coverage"] = "open"
        if target := aliases.get(entity):
            if review or entity not in pages or target not in curated or target not in pages:
                raise ValueError(f"Incomplete canonical alias record for {entity}: {target}")
            item["coverage"] = "alias"
            item["alias"] = target
            family = item["family"] = (
                "public-adaptor-aliases" if item["module"] == "bigip_control.adaptor" else "public-error-aliases"
            )
        if base := implementation.get(entity):
            target = base["public"]
            private = any(segment.startswith("_") for segment in entity.split("."))
            if review or entity in aliases or not private or entity not in pages or target not in curated:
                raise ValueError(f"Incomplete generated implementation reference for {entity}: {target}")
            item["coverage"] = "implementation"
            item["implementation"] = target
            family = item["family"] = "generated-model-implementation"
        if review:
            required = ("context", "effect", "usage", "diagram", "example", "terms")
            family_record = manifest["families"].get(family, {})
            entry = family_record.get("source", "")
            diagram = diagrams.get(review.get("diagram"), review.get("diagram"))
            if (entity not in pages or any(not review.get(key) for key in required)
                    or not entry or not (ROOT / entry).is_file()
                    or not (ROOT / "bindings/diagrams" / f"{diagram}.dot").is_file()):
                raise ValueError(f"Incomplete candidate record for {entity}")
            item["coverage"] = "candidate"
            filename = references["api_filenames"].get(entity, entity)
            item["review"] = {
                **review, "source": entry, "page": f"{filename}.html", "expected": family_record["expected"],
                "arguments": family_record.get("arguments", []), "inputs": family_record.get("inputs", []),
                "output_excerpt": family_record.get("output_excerpt", family_record["expected"]),
            }

        if word:
            item["coverage"] = "candidate"
            item["word"] = word
        if projection := projections.get(entity):
            item["projection"] = projection
            if projection.get("review"):
                item["coverage"] = "candidate"
        if edit := edits.get(entity):
            item["draft"] = edit

        subtotal = counts.setdefault(family, Counter())
        subtotal["public"] += item["coverage"] != "implementation"
        subtotal["generated"] += item["generated"]
        subtotal["indexed"] += item["indexed"]
        subtotal["projections"] += "projection" in item
        subtotal["drafts"] += "draft" in item
        subtotal[item["coverage"]] += 1

    return {"families": counts, "entities": dict(sorted(inventory.items()))}


class Rendered(HTMLParser):
    def __init__(self, value):
        super().__init__()
        self.ids = set()
        self.links = []
        self.text = []
        self.feed(value)

    def handle_starttag(self, tag, attributes):
        attributes = dict(attributes)
        if "id" in attributes:
            self.ids.add(attributes["id"])
        if tag == "a" and "href" in attributes:
            self.links.append(attributes)

    def handle_data(self, value):
        self.text.append(value)


def visible_rst(text):
    plain = re.sub(r":[\w:]+:`(?P<label>[^`]+)`",
                   lambda match: match["label"].split(" <")[0], text)
    return plain.replace("``", "")


def example_source(review):
    source = (ROOT / review["source"]).read_text(encoding="utf-8")
    if not (snippet := review.get("snippet")):
        return source
    for node in ast.parse(source).body:
        if isinstance(node, DECLARATION) and node.name == snippet:
            return ast.get_source_segment(source, node)
    raise ValueError(f"{review['source']}: missing named example {snippet}")


def verify_examples(inventory):
    examples = {
        (record["review"]["source"], *record["review"]["arguments"]): record["review"]["expected"]
        for record in inventory.values() if "review" in record
    }

    def run(example):
        (source, *arguments), expected = example
        process = subprocess.run(
            [sys.executable, str(ROOT / source), *arguments], cwd=ROOT, timeout=60,
            capture_output=True, text=True, check=False,
        )
        if process.returncode or process.stdout.strip() != expected.strip():
            return f"{source} {arguments!r}: expected {expected!r}; got {process.stdout!r} {process.stderr!r}"
        return None

    with ThreadPoolExecutor(os.cpu_count()) as pool:
        failures = [failure for failure in pool.map(run, sorted(examples.items())) if failure]
    words = {symbol: item["word"] for symbol, item in inventory.items() if "word" in item}
    if words:
        source = ROOT / "bindings/python/examples/adaptor/catalogue_word.py"
        classify = runpy.run_path(str(source))["classify"]
        for symbol, word in words.items():
            kind = getattr(import_module(word["module"]), word["name"])
            if classify(kind, word["known"]) != (word["known"], True):
                failures.append(f"{symbol}: example known value does not match the installed binding")
            if classify(kind, word["unknown"]) != (word["unknown"], False):
                failures.append(f"{symbol}: example unknown value does not match the installed binding")
            if {member.name: member.value for member in kind} != word["values"]:
                failures.append(f"{symbol}: the installed enum differs from the checked-in definition")
            if word.get("engine"):
                module = import_module(word["module"])
                for entry in (word, *word["alternate_owners"]):
                    owner = getattr(module, entry["owner"].rpartition(".")[2])
                    if getattr(getattr(owner, entry["field"]), "_word", None) is not kind:
                        failures.append(f"{symbol}: installed {owner.__name__}.{entry['field']} uses a different type")
    projections = [item["projection"] for item in inventory.values() if "projection" in item]
    if projections:
        source = ROOT / "bindings/python/examples/adaptor/catalogue_observation.py"
        read_field = runpy.run_path(str(source))["read_field"]
        for entry in projections:
            kind = getattr(import_module(entry["module"]), entry["name"])
            value = read_field(kind, entry["property"], entry["field"], entry["value"], entry["path"])
            if f"{kind.KIND} {entry['property']}: {value}" != entry["expected"]:
                failures.append(f"{entry['kind']}: recorded property does not match the example")
    drafts = [item["draft"] for item in inventory.values() if "draft" in item]
    if drafts:
        source = ROOT / "bindings/python/examples/adaptor/catalogue_edit.py"
        edit_field = runpy.run_path(str(source))["edit_field"]
        for entry in drafts:
            kind = getattr(import_module(entry["module"]), entry["owner"])
            value = edit_field(kind, entry["property"], entry["clear"], entry["value"], entry["path"])
            if f"{kind.KIND} {entry['property']}: {value}; zero device requests" != entry["expected"]:
                failures.append(f"{entry['kind']}: typed draft does not match the example")
    return failures


def class_at(symbol):
    module, _, name = symbol.rpartition(".")
    return getattr(import_module(module), name)


def validate_reference_page(site, entity, target):
    page = site / "api" / f"{entity}.html"
    if entity not in rendered_ids(page):
        return [f"{entity}: the reference page or class anchor is missing"]
    problems = []
    document = Rendered(page.read_text(encoding="utf-8"))
    if not any(urlsplit(link["href"]).fragment == target and has_local_target(page, link["href"])
               for link in document.links):
        problems.append(f"{entity}: missing link to the public class {target}")
    index = site / "index.html"
    navigation = Rendered(index.read_text(encoding="utf-8"))
    if not any(urlsplit(link["href"]).path == f"api/{entity}.html" for link in navigation.links):
        problems.append(f"{entity}: missing link from the API index")
    return problems


def validate_rendered(site, inventory):
    site = site.resolve()
    failures = []
    for entity, item in inventory.items():
        if alias := item.get("alias"):
            if class_at(entity) is not class_at(alias):
                failures.append(f"{entity}: the import is not the same object as {alias}")
            failures.extend(validate_reference_page(site, entity, alias))
            if item["module"] == "bigip_control.adaptor":
                original = rendered_ids(site / "api" / f"{alias}.html")
                for anchor in sorted(original):
                    if anchor.startswith(f"{alias}."):
                        owning_anchor = entity + anchor.removeprefix(alias)
                        if owning_anchor not in original:
                            failures.append(f"{entity}: missing owning member anchor {owning_anchor}")
        if public := item.get("implementation"):
            if not issubclass(class_at(public), class_at(entity)):
                failures.append(f"{entity}: the public class {public} does not extend the base")
            failures.extend(validate_reference_page(site, entity, public))
        if word := item.get("word"):
            failures.extend(validate_word(site, entity, word))
        if projection := item.get("projection"):
            failures.extend(validate_generated_model(site, entity, projection))
        if draft := item.get("draft"):
            failures.extend(validate_generated_model(site, entity, draft))
        review = item.get("review")
        if not review:
            continue
        page = site / "api" / review.get("page", f"{entity}.html")
        if not page.is_file():
            failures.append(f"{entity}: rendered API page is missing")
            continue
        html = page.read_text(encoding="utf-8")
        document = Rendered(html)
        body = " ".join("".join(document.text).split()).replace("’", "'")
        namespace = page.stem.replace(".", "-").replace("_", "-").lower()
        example_id = review.get("example_id", f"{namespace}-{review['example']}")
        diagram_id = review.get("diagram_id", f"{namespace}-{review['diagram']}-diagram")
        diagram_ids = (diagram_id, *review.get("extra_diagrams", ()))
        required_ids = {entity, example_id, *diagram_ids, *review.get("section_ids", ("system-context",))}
        required_ids.update(f"{entity}.{member}" for member in review.get("required_members", ()))
        linked_members = {f"{entity}.{member}" for member in review.get("linked_members", ())}
        required_ids.update(linked_members)
        required_ids.update(f"{entity}.{field['name']}" for field in review.get("public_fields", ()))
        if previous_effect := review.get("legacy_generated_effect"):
            required_ids.update({previous_effect, "next-use", f"{namespace}-diagram", f"{namespace}-python-example"})
        for fragment in sorted(required_ids - document.ids):
            failures.append(f"{entity}: missing #{fragment}")
        for key in ("context", "effect", "usage"):
            if visible_rst(review[key]) not in body:
                failures.append(f"{entity}: missing entity-specific {key}")

        for call in review.get("calls", ()):
            method = f"{entity}.{call['method']}"
            links = [link["href"] for link in document.links if urlsplit(link["href"]).fragment == method]
            if visible_rst(call["effect"]) not in body or not any(has_local_target(page, href) for href in links):
                failures.append(f"{entity}: missing method effect or link for {method}")
        if " ".join(review["output_excerpt"].split()) not in body:
            failures.append(f"{entity}: missing expected example output")
        if not review["expected"].startswith(review["output_excerpt"]):
            failures.append(f"{entity}: the output excerpt differs from the verified output")
        for entry in (review["source"], *review["inputs"]):
            source = ROOT / entry
            downloads = [
                page.parent / unquote(urlsplit(link["href"]).path) for link in document.links
                if "_downloads/" in link["href"] and unquote(urlsplit(link["href"]).path).endswith(f"/{source.name}")
            ]
            if not any(path.is_file() and path.read_bytes() == source.read_bytes() for path in downloads):
                failures.append(f"{entity}: the downloaded {source.name} is missing or differs from source")

        example = re.search(rf'id="{re.escape(example_id)}".*?<pre>(.*?)</pre>', html, re.S)
        if example is None or 'highlight-python' not in example[0]:
            failures.append(f"{entity}: missing the highlighted example")
        else:
            copied = Rendered(example[1])
            source = example_source(review)
            if "".join(copied.text).strip() != source.strip():
                failures.append(f"{entity}: copied Python differs from the executable source")
            links = copied.links
            fragments = {urlsplit(link["href"]).fragment for link in links}
            if entity not in fragments and not any(fragment.startswith(f"{entity}.") for fragment in fragments):
                failures.append(f"{entity}: the example does not link to this entity")
            for member in sorted(linked_members - fragments):
                failures.append(f"{entity}: the example does not link to {member}")
            for link in links:
                if not has_local_target(page, link["href"]):
                    failures.append(f"{entity}: unresolved example link {link['href']}")

        for term in review["terms"]:
            fragment = f"term-{term.replace(' ', '-')}"
            links = [link for link in document.links if urlsplit(link["href"]).fragment == fragment]
            if not any(link.get("title") and has_local_target(page, link["href"]) for link in links):
                failures.append(f"{entity}: unresolved glossary term or missing hover {term}")

        for current_diagram in diagram_ids:
            diagram = re.search(
                rf'id="{re.escape(current_diagram)}".*?<object data="([^"]+)"', html, re.S,
            )
            if diagram is None:
                failures.append(f"{entity}: missing linked context diagram {current_diagram}")
                continue
            svg = (page.parent / diagram[1]).resolve()
            if not svg.is_file():
                failures.append(f"{entity}: missing diagram asset {diagram[1]}")
                continue
            nodes = [
                anchor.get("{http://www.w3.org/1999/xlink}href")
                for anchor in ElementTree.parse(svg).iter("{http://www.w3.org/2000/svg}a")
            ]
            if not nodes:
                failures.append(f"{entity}: the diagram {current_diagram} has no links")
            fragments = {urlsplit(href).fragment for href in nodes if href}
            own_targets = {entity, *(f"{entity}.{member}" for member in item["members"])}
            if current_diagram == diagram_id:
                if fragments.isdisjoint(own_targets):
                    failures.append(f"{entity}: the diagram does not link to this entity or a declared member")
                for member in sorted(linked_members - fragments):
                    failures.append(f"{entity}: the diagram does not link to {member}")
            for href in nodes:
                if not href or not has_local_target(svg, href):
                    failures.append(f"{entity}: unresolved diagram link {href}")
    return failures


def check_example_syntax(example, issues):
    if example is None:
        return
    try:
        ast.parse("".join(Rendered(example[1]).text))
    except SyntaxError as error:
        issues.append(f"invalid Python example at line {error.lineno}: {error.msg}")


def validate_word(site, entity, word):
    page = site / "api" / f"{entity}.html"
    if not page.is_file():
        return [f"{entity}: generated vocabulary page is missing"]
    html = page.read_text(encoding="utf-8")
    document = Rendered(html)
    example_id = f"{word['diagram']}-python-example"
    diagram_id = f"{word['diagram']}-diagram"
    ids = {entity, f"{entity}.is_known", example_id, diagram_id}
    ids.update(f"{entity}.{value}" for value in word["values"])
    issues = [f"missing {fragment}" for fragment in sorted(ids - document.ids)]

    owner = f"{word['owner']}.html#{word['owner']}.{word['field']}"
    if not any(link["href"] == owner and has_local_target(page, owner) for link in document.links):
        issues.append("missing exact owning field link")
    example = re.search(rf'id="{re.escape(example_id)}".*?<pre>(.*?)</pre>', html, re.S)
    check_example_syntax(example, issues)
    local_links = Rendered(example[1]).links if example else []
    destination_ids = {urlsplit(link["href"]).fragment for link in local_links
                       if has_local_target(page, link["href"])}
    if not {entity, f"{entity}.is_known"} <= destination_ids:
        issues.append("missing linked type and is_known in the code")
    term = "Fixture" if word.get("engine") else "Observation"
    if not any(link["href"].endswith(f"glossary.html#term-{term}") and link.get("title")
               and has_local_target(page, link["href"]) for link in document.links):
        issues.append(f"missing glossary link or hover for {term}")
    if word.get("engine"):
        parse = f"{word['module']}.parse"
        href = f"{parse}.html#{parse}"
        if not any(link["href"] == href and has_local_target(page, href) for link in document.links):
            issues.append("missing exact engine parse link")
    for alternate in word.get("alternate_owners", ()):
        owner, field = alternate["owner"], alternate["field"]
        href = f"{owner}.html#{owner}.{field}"
        if not any(link["href"] == href and has_local_target(page, href) for link in document.links):
            issues.append(f"missing alternate owning field link {owner}.{field}")

    diagram = re.search(rf'id="{re.escape(diagram_id)}".*?<object data="([^"]+)"', html, re.S)
    if diagram:
        svg = (page.parent / diagram[1]).resolve()
        links = {
            anchor.get("{http://www.w3.org/1999/xlink}href")
            for anchor in ElementTree.parse(svg).iter("{http://www.w3.org/2000/svg}a")
        } if svg.is_file() else set()
        expected = {entity, f"{entity}.is_known", f"{word['owner']}.{word['field']}"}
        actual = {urlsplit(href).fragment for href in links if href and has_local_target(svg, href)}
        if actual != expected:
            issues.append("diagram does not link the type, flag and owning field")
    else:
        issues.append("missing linked diagram")

    if " ".join(word["expected"].split()) not in " ".join("".join(document.text).split()):
        issues.append("missing expected example result")
    return [f"{entity}: {issue}" for issue in issues]


def validate_generated_model(site, entity, entry):
    page = site / "api" / f"{entity}.html"
    if not page.is_file():
        return [f"{entity}: generated model page is missing"]
    html = page.read_text(encoding="utf-8")
    document = Rendered(html)
    example_id = f"{entry['diagram']}-python-example"
    diagram_id = f"{entry['diagram']}-diagram"
    field = f"{entity}.{entry['property']}"
    expected_ids = {entity, field, example_id, diagram_id}
    if previous_heading := entry.get("previous_heading"):
        expected_ids.add(previous_heading)
    expected_code = {entity, field, "bigip_control.View.get"}
    expected_diagram = expected_code | {"bigip_control.Device.load"}
    if clear := entry.get("clear"):
        method = f"{entity}.{clear}"
        expected_ids.add(method)
        expected_code = {entity, field, method, "bigip_control.Device.key", "bigip_control.Transaction.edit"}
        expected_diagram = {entity, field, method, "bigip_control.Transaction.edit",
                            "bigip_control.Transaction.commit"}
    issues = [f"missing {fragment}" for fragment in sorted(expected_ids - document.ids)]
    example = re.search(rf'id="{re.escape(example_id)}".*?<pre>(.*?)</pre>', html, re.S)
    check_example_syntax(example, issues)
    local_links = Rendered(example[1]).links if example else []
    destination_ids = {urlsplit(link["href"]).fragment for link in local_links
                       if has_local_target(page, link["href"])}
    if not expected_code <= destination_ids:
        issues.append("missing exact model API links in example")

    diagram = re.search(rf'id="{re.escape(diagram_id)}".*?<object data="([^"]+)"', html, re.S)
    svg = (page.parent / diagram[1]).resolve() if diagram else None
    if svg and svg.is_file():
        links = {
            anchor.get("{http://www.w3.org/1999/xlink}href")
            for anchor in ElementTree.parse(svg).iter("{http://www.w3.org/2000/svg}a")
        }
        actual = {urlsplit(href).fragment for href in links if href and has_local_target(svg, href)}
        if actual != expected_diagram:
            issues.append("missing exact type, property or data path links in diagram")
    else:
        issues.append("missing linked diagram")

    body = " ".join("".join(document.text).split())
    if " ".join(entry["expected"].split()) not in body:
        issues.append("missing expected example result")
    if review := entry.get("review"):
        for key in ("context", "effect", "usage"):
            if " ".join(visible_rst(review[key]).split()) not in body:
                issues.append(f"missing reviewed {key}")
        if not any(
            link.get("title") and urlsplit(link["href"]).fragment == "term-Observation"
            and has_local_target(page, link["href"])
            for link in document.links
        ):
            issues.append("missing Observation glossary link or hover")
    return [f"{entity}: {issue}" for issue in issues]


def validate_async_signatures(site, inventory):
    failures = []
    for entity, item in inventory.items():
        awaitable = {name for name, kind in item["members"].items() if kind == "awaitable"}
        if not item["indexed"] or not awaitable:
            continue
        # Owning import pages link to the class reference. The reference owns
        # both the original method signature and its owning-namespace anchor.
        reference = item.get("alias", entity)
        path = site / "api" / f"{reference}.html"
        if not path.is_file():
            failures.append(f"{entity}: async class reference is missing")
            continue
        text = path.read_text(encoding="utf-8")
        marked = []
        for signature in re.findall(r"<dt\b[^>]*>.*?</dt>", text, re.S):
            prefix = signature.split('<span class="sig-name', 1)[0]
            if '<span class="k"><span class="pre">async</span></span>' in prefix:
                marked.append(Rendered(signature).ids)
        for method in sorted(awaitable):
            fragment = f"{entity}.{method}"
            if not any({fragment, f"{reference}.{method}"} <= anchors for anchors in marked):
                failures.append(f"{fragment}: missing async signature marker")
    return failures


@lru_cache(maxsize=256)
def rendered_ids(path):
    return Rendered(path.read_text(encoding="utf-8")).ids if path.is_file() else set()


def has_local_target(document, href):
    url = urlsplit(href)
    if url.scheme or url.netloc or not url.fragment:
        return False
    target = document.parent / unquote(url.path) if url.path else document
    return unquote(url.fragment) in rendered_ids(target.resolve())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", action="store_true", help="emit every entity and declared member")
    parser.add_argument("--html", type=Path, help="verify the candidate entries in this rendered Sphinx root")
    parser.add_argument("--run-examples", action="store_true", help="run the curated fixture examples once per family")
    parser.add_argument("--require-complete", action="store_true", help="fail if any entity is open")
    args = parser.parse_args()
    result = report(include_runtime=bool(args.html or args.run_examples))
    if args.json:
        print(json.dumps(result, indent=2))
    else:
        print(f"{'family':40} {'public':>7} {'generated':>9} {'indexed':>7} {'candidates':>10} {'aliases':>7} {'implementation':>14} {'projections':>11} {'drafts':>7} {'open':>7}")
        total = Counter()
        columns = ("public", "generated", "indexed", "candidate", "alias", "implementation", "projections", "drafts", "open")
        for family, counts in sorted(result["families"].items()):
            print(f"{family:40}" + "".join(f"{counts[key]:>{width}} "
                                          for key, width in zip(columns, (8, 9, 7, 10, 8, 15, 11, 7, 7))))
            total.update(counts)
        print(f"{'TOTAL':40}" + "".join(f"{total[key]:>{width}} "
                                      for key, width in zip(columns, (8, 9, 7, 10, 8, 15, 11, 7, 7))))
    failures = validate_rendered(args.html, result["entities"]) if args.html else []
    if args.html:
        failures.extend(validate_async_signatures(args.html, result["entities"]))
    if args.run_examples:
        failures.extend(verify_examples(result["entities"]))
    if failures:
        print("\n".join(failures), file=sys.stderr)
    return int(bool(failures) or args.require_complete
               and any(item["coverage"] == "open" for item in result["entities"].values()))


if __name__ == "__main__":
    raise SystemExit(main())
