# SPDX-License-Identifier: MIT

"""Inventory the public management contract and audit explicit binding coverage."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import tomllib

from binding_catalogue import ROOT, TMSH_READS, rest_routes, route_methods, tmsh_topics

EVIDENCE = ROOT / "bindings/coverage.toml"
PROTOCOL = tuple(ROOT / "bindings/protocol/src" / name for name in ("lib.rs", "adaptor/operations.rs"))
SAFE_INSPECTION = {"GET", "HEAD", "OPTIONS"}


# Stable exported namespaces provide an initial grouping. A reviewed contract
# supplies the narrower layer. The blocking::Device facade spans several
# layers, so its remaining methods need explicit review.
RUST_LAYER_NAMESPACES = {
    "transport": "Transport",
    "driver": "Driver",
    "blocking::Driver": "Driver",
    "blocking::DriverRoute": "Driver",
    "blocking::ListDriver": "Driver",
    "blocking::CacheOptions": "Driver",
    "model": "Model",
    "field": "Model",
    "projection": "Model",
    "tls": "Model",
    "variable": "Model",
    "managed": "Adaptor",
    "files": "Adaptor",
    "stats": "Adaptor",
    "blocking::Adaptor": "Adaptor",
    "blocking::Transaction": "Execution",
    "blocking::Prepared": "Execution",
    "blocking::Run": "Execution",
    "blocking::CommitOutcome": "Execution",
    "journal": "Execution",
    "record": "Execution",
    "order": "Planner",
    "application": "Application",
    "application::as3": "Workload engine",
    "application::declared": "Workload engine",
    "application::fast": "Workload engine",
    "application::iapps": "Workload engine",
    "application::iapps_lx": "Workload engine",
    "baseline::onboarding": "Onboarding",
    "estate": "Estate",
    "blocking::Estate": "Estate",
    "blocking::EstateTransaction": "Orchestrator",
    "blocking::PreparedEstate": "Orchestrator",
}


class Crate:
    """The rustdoc JSON of one package, with access to the packages that it re-exports."""

    def __init__(self, data, open_crate):
        if data["includes_private"]:
            raise ValueError("use the public rustdoc JSON")
        self.index = data["index"]
        self.paths = data["paths"]
        self.root = self.get(data["root"])
        self.defined = {tuple(entry["path"]): item_id for item_id, entry in self.paths.items()
                        if entry["crate_id"] == 0}
        self.open_crate = open_crate

    def get(self, item_id):
        return self.index.get(str(item_id))

    def resolve(self, item_id):
        """Return the defining package and item, using its public rustdoc JSON."""
        local = self.get(item_id)
        if local and local["crate_id"] == 0:
            return self, local
        entry = self.paths.get(str(item_id))
        other = entry and self.open_crate(entry["path"][0])
        target = other and other.get(other.defined.get(tuple(entry["path"])))
        return (other, target) if target else None


def public_api(data, read=lambda _name: None):
    """Return the public items of a package, with its re-exports and associated items.

    `read` returns the rustdoc JSON of another package by crate name. It returns None
    if the package is not in this inventory.
    """
    items = {}
    opened = {}

    def open_crate(name):
        if name not in opened:
            other = read(name)
            opened[name] = other and Crate(other, open_crate)
        return opened[name]

    def children(crate, path, ids, *, public_only):
        for item_id in ids:
            item = crate.get(item_id)
            if item and (not public_only or item["visibility"] == "public"):
                item_name = item["name"] or str(ids.index(item_id))
                walk(crate, item, (*path, item_name))

    def fields(crate, path, shape, *, public_only):
        if isinstance(shape, dict):
            ids = shape.get("tuple", shape.get("plain", {}).get("fields", []))
            children(crate, path, ids, public_only=public_only)

    def module_children(crate, module, path, shadowed=frozenset(), expanding=frozenset()):
        if id(module) in expanding:
            return
        explicit = []
        globs = []
        for item_id in module["inner"]["module"]["items"]:
            item = crate.get(item_id)
            if not item or item["visibility"] != "public":
                continue
            use = item["inner"].get("use")
            if use and use["is_glob"]:
                globs.append(use)
            else:
                name = use["name"] if use else item["name"]
                explicit.append((name or str(item_id), item))
        # A declaration or explicit import wins over a glob in the same module.
        shadowing = shadowed | {name for name, _ in explicit}
        for use in globs:
            target = crate.resolve(use["id"])
            if not target or "module" not in target[1]["inner"]:
                raise ValueError(f"cannot resolve glob re-export from public Rustdoc JSON: {use['source']}")
            module_children(*target, path, shadowing, expanding | {id(module)})
        for name, item in explicit:
            if name not in shadowed:
                walk(crate, item, (*path, name))

    def walk(crate, item, path):
        if item["crate_id"] != 0:
            return
        (kind, body), = item["inner"].items()
        if kind == "use":
            if target := crate.resolve(body["id"]):
                walk(*target, path)
            else:
                items["::".join(path)] = {"kind": "external re-export", "source": body["source"]}
            return
        if path:
            items["::".join(path)] = {
                "kind": kind,
                "source": (item["span"] or {}).get("filename"),
            }
        if kind == "module":
            module_children(crate, item, path)
        if kind == "trait":
            children(crate, path, body["items"], public_only=False)
        if kind == "struct":
            fields(crate, path, body["kind"], public_only=True)
        if kind == "union":
            children(crate, path, body["fields"], public_only=True)
        if kind == "variant":
            fields(crate, path, body["kind"], public_only=False)
            if isinstance(body["kind"], dict) and "struct" in body["kind"]:
                children(crate, path, body["kind"]["struct"]["fields"], public_only=False)
        if kind == "enum":
            children(crate, path, body["variants"], public_only=False)
        for impl_id in body.get("impls", ()) if isinstance(body, dict) else ():
            impl = crate.get(impl_id)
            if not impl or not impl["span"]:
                continue
            declaration = impl["inner"]["impl"]
            if declaration["trait"] is None:
                children(crate, path, declaration["items"], public_only=True)
            elif declaration["blanket_impl"] is None and not declaration["is_synthetic"]:
                trait = declaration["trait"]["path"]
                implementation = (*path, f"impl {trait}")
                items["::".join(implementation)] = {
                    "kind": "trait implementation", "source": impl["span"]["filename"],
                }
                children(crate, implementation, declaration["items"], public_only=False)

    crate = Crate(data, open_crate)
    if crate.root is None:
        raise ValueError("use the public rustdoc JSON for bigip-control")
    walk(crate, crate.root, ())
    return dict(sorted(items.items()))


def operations():
    source = "".join(path.read_text(encoding="utf-8") for path in PROTOCOL)
    dispatches = re.findall(r"match operation \{\n(.*?)\n        _ =>", source, re.S)
    return {
        method
        for dispatch in dispatches
        for line in re.findall(r'^        ("\w+"(?:\s+\| "\w+")*) =>', dispatch, re.M)
        for method in re.findall(r'"(\w+)"', line)
    }


def rest_inventory():
    return {
        f"rest:{method} {row['path']}": {
            "family": "iControl REST",
            "driver": "inspection" if method in SAFE_INSPECTION else "catalogue only",
        }
        for row in rest_routes()
        for method in sorted(route_methods(row))
    }


def inventory(rustdoc, settings, read=lambda _name: None):
    public = public_api(rustdoc, read)
    items = {f"rust:{name}": {"family": "Rust API", **entry} for name, entry in public.items()}
    for name in sorted(operations()):
        items[f"operation:{name}"] = {"family": "Binding protocol"}
    items.update(rest_inventory())
    for path, title in tmsh_topics():
        items[f"tmsh:{path}"] = {
            "family": "tmsh",
            "title": title,
            "driver": "managed list" if title in TMSH_READS else "catalogue only",
        }
    archive = "driver::archive::Format::"
    for name, entry in public.items():
        if not name.startswith(archive) or entry["kind"] != "variant":
            continue
        format_name = name.removeprefix(archive).lower()
        items[f"archive:{format_name}"] = {"family": "Archive"}
        for kind, properties in settings["archive_projections"].items():
            for field in properties:
                items[f"archive:{format_name}:{kind}.{field}"] = {
                    "family": "Archive", "driver": "conditional projection",
                }
    return dict(sorted(items.items()))


def check_source(path, label):
    source = (ROOT / path).resolve()
    if not source.is_relative_to(ROOT) or not source.is_file():
        raise ValueError(f"missing {label}: {path}")


def check_manual(manual, site):
    if not manual:
        raise ValueError("missing native reference")
    path, _, anchor = manual.partition("#")
    if Path(path).suffix != ".html":
        raise ValueError(f"manual must name a rendered HTML reference: {manual}")
    if site is not None:
        document = (site / path).resolve()
        if (not document.is_relative_to(site.resolve()) or not document.is_file()
                or (anchor and f'id="{anchor}"' not in document.read_text())):
            raise ValueError(f"missing rendered reference: {manual}")


def archive_manual(language, item):
    _family, format_name, *fields = item.split(":")
    field = fields[0].replace(".", "/") if fields else "index"
    return f"reference/{language}/archive/{format_name}/{field}.html#{language}"


def audit_unavailable(items, covered, settings, site):
    families = {}
    for key, item in items.items():
        families.setdefault(item["family"], set()).add(key)
    unavailable = []
    assigned = {language: set() for language in covered}
    for entry in settings.get("unavailable", ()):
        language = entry["language"]
        family = entry["family"]
        selected = entry.get("items")
        if group := entry.get("group"):
            selected = [*(selected or ()), *settings["proof_groups"][group]]
        # Only a driver can be absent as a whole. For other items, the record must name each one.
        if (language not in covered or family not in families or not entry["reason"].strip()
                or (selected is None and family not in {"iControl REST", "tmsh", "Archive"})):
            raise ValueError(f"invalid driver availability record: {entry}")
        if selected is not None and (not isinstance(selected, list) or not selected
                                     or not all(isinstance(item, str) for item in selected)):
            raise ValueError(f"invalid unavailable items for {language} {family}")
        keys = set(selected) if selected is not None else families[family]
        if selected is not None and (len(keys) != len(selected) or keys - families[family]):
            raise ValueError(f"invalid unavailable items for {language} {family}: {selected}")
        if overlap := keys.intersection(assigned[language]):
            raise ValueError(f"duplicate {language} unavailability: {min(overlap)}")
        if overlap := keys.intersection(covered[language]):
            raise ValueError(f"unavailable driver overlaps {language} coverage: {min(overlap)}")
        check_source(entry["test"], f"{language} availability test")
        check_manual(entry["manual"], site)
        assigned[language].update(keys)
        row = {**entry, "items": len(keys)}
        if selected is not None:
            row["item_keys"] = sorted(keys)
        unavailable.append(row)
    return unavailable


def coverage_summary(items, covered, unavailable):
    totals = Counter(item["family"] for item in items.values())
    excluded = {language: Counter() for language in covered}
    for entry in unavailable:
        excluded[entry["language"]][entry["family"]] += entry["items"]
    summary = {}
    for language, records in covered.items():
        recorded = Counter(items[item]["family"] for item in records)
        summary[language] = {
            family: {
                "covered": recorded[family],
                "unavailable": excluded[language][family],
                "unrecorded": total - recorded[family] - excluded[language][family],
            }
            for family, total in sorted(totals.items())
        }
    return summary


def rust_operation_inventory(items, contracts):
    """Count callable Rust export paths in the supplied Rustdoc inventory.

    Aliases remain separate paths. Trait declarations count their callable
    members; concrete implementations do not introduce separate contracts.
    """
    contract_layers = {}
    for contract in contracts.values():
        for path in (contract["rust"], *contract.get("rust_companions", ())):
            contract_layers.setdefault(path, set()).add(contract["layer"])

    def layer_of(key, parts):
        if layers := contract_layers.get(key):
            return next(iter(layers)) if len(layers) == 1 else "Unclassified"
        for end in range(len(parts) - 1, 0, -1):
            if layer := RUST_LAYER_NAMESPACES.get("::".join(parts[:end])):
                return layer
        return "Unclassified"

    groups = {}
    unresolved = []
    implementation_methods = 0
    for key, entry in sorted(items.items()):
        if entry["family"] != "Rust API":
            continue
        if entry.get("kind") == "external re-export":
            unresolved.append(key)
        if entry.get("kind") != "function":
            continue
        parts = key.removeprefix("rust:").split("::")
        if any(part.startswith("impl ") for part in parts):
            implementation_methods += 1
            continue
        matched = key in contract_layers
        layer = groups.setdefault(layer_of(key, parts), {})
        namespace = "::".join(parts[:-1]) or "(root)"
        group = layer.setdefault(namespace, {"total": 0, "matched": 0, "unmatched": []})
        group["total"] += 1
        group["matched"] += matched
        if not matched:
            group["unmatched"].append(key)

    by_layer = {}
    for layer, namespaces in sorted(groups.items()):
        total = sum(group["total"] for group in namespaces.values())
        matched = sum(group["matched"] for group in namespaces.values())
        by_layer[layer] = {
            "total": total, "matched": matched, "unmatched": total - matched,
            "namespaces": dict(sorted(namespaces.items())),
        }
    return {
        **{heading: sum(bucket[heading] for bucket in by_layer.values())
           for heading in ("total", "matched", "unmatched")},
        "by_layer": by_layer,
        "unresolved_reexports": unresolved,
        "excluded_trait_implementation_methods": implementation_methods,
    }


def parity_inventory(items, settings, site):
    """Report reviewed contracts without changing the existing coverage gate."""
    languages = settings["languages"]
    owners = settings.get("parity_owners", {})
    baseline = settings.get("parity_baseline", {}).get("revision")
    if baseline is not None and not re.fullmatch(r"[a-f0-9]{64}", baseline):
        raise ValueError("invalid parity baseline revision")
    if owners.keys() - languages.keys() or not all(owner.strip() for owner in owners.values()):
        raise ValueError("invalid parity owner")
    contracts = {}
    summary = {language: {} for language in languages}
    for contract in settings.get("parity_contract", ()):
        key = contract["id"]
        layer = contract["layer"]
        rust = contract["rust"]
        if (key in contracts or not re.fullmatch(r"[a-z][a-z0-9]*(?:[.-][a-z0-9]+)+", key)
                or not layer.strip() or not rust.startswith("rust:") or rust == "rust:"
                or not contract["scope"].strip() or not contract["owner"].strip()):
            raise ValueError(f"invalid or duplicate parity contract: {key}")
        companions = contract.get("rust_companions", [])
        if (not isinstance(companions, list) or not all(isinstance(name, str) and name.startswith("rust:")
                and name != "rust:" for name in companions) or len({rust, *companions}) != len(companions) + 1):
            raise ValueError(f"invalid Rust companion exports: {key}")
        bindings = contract.get("bindings", {})
        gaps = contract.get("open", {})
        if (bindings.keys() | gaps.keys()) - languages.keys():
            raise ValueError(f"unknown language in parity contract: {key}")
        if bindings.keys() & gaps.keys() or not all(reason.strip() for reason in gaps.values()):
            raise ValueError(f"invalid open parity entry: {key}")
        report = {
            "layer": layer, "rust": rust, "scope": contract["scope"], "owner": contract["owner"],
            "rust_inventory": "listed" if rust in items else "not enumerated",
            "rust_companions": companions,
            "rust_feature": contract.get("rust_feature"),
            "bindings": {},
        }
        for language in languages:
            binding = bindings.get(language, {})
            if binding:
                if binding.keys() - {"symbol", "source", "fixture", "manual"}:
                    raise ValueError(f"invalid parity entry point fields: {key} {language}")
                if not binding.get("symbol", "").strip() or not binding.get("source"):
                    raise ValueError(f"missing parity entry point: {key} {language}")
                check_source(binding["source"], f"{language} parity entry point")
                if fixture := binding.get("fixture"):
                    check_source(fixture, f"{language} parity fixture")
                if manual := binding.get("manual"):
                    check_manual(manual, site)
            # Source links and fixture files establish entry points to review.
            # Verification at an exact installed, connected or published revision is separate.
            report["bindings"][language] = {
                **binding,
                "owner": owners.get(language, contract["owner"]),
                "public_api": "present" if binding else "open" if language in gaps else "unreviewed",
                "gap": gaps.get(language),
                "installed": "unrecorded",
                "connected": "unrecorded",
                "published_docs": "unrecorded",
            }
            counts = summary[language].setdefault(layer, {
                "contracts": 0, "public_api": 0, "open_api": 0, "fixture_source": 0, "manual_source": 0,
                "installed": 0, "connected": 0, "published_docs": 0,
            })
            counts["contracts"] += 1
            counts["public_api"] += bool(binding)
            counts["open_api"] += language in gaps
            counts["fixture_source"] += bool(binding.get("fixture"))
            counts["manual_source"] += bool(binding.get("manual"))
        contracts[key] = report
    return {
        "baseline_revision": baseline,
        "contracts": contracts,
        "summary_by_layer": summary,
        "rust_operations": rust_operation_inventory(items, contracts),
    }


def add_parity_evidence(report, receipts, revision):
    """Attach explicit, revision-bound proof records without inferring results from source links."""
    if not re.fullmatch(r"[a-f0-9]{64}", revision):
        raise ValueError("parity evidence requires a full SHA-256 source revision")
    if "evidence_revision" in report:
        raise ValueError("collect parity evidence for a report in one pass")
    subjects = {"installed": "fixture", "connected": "symbol", "published_docs": "manual"}
    fields = {"contract", "language", "kind", "subject", "scope", "artifact", "sha256"}
    seen = set()
    hashes = {}
    accepted = []
    for path in receipts:
        location = path.resolve()
        raw = location.read_bytes()
        receipt = json.loads(raw)
        receipt_digest = hashlib.sha256(raw).hexdigest()
        if (not isinstance(receipt, dict) or set(receipt) != {"version", "revision", "proof"}
                or type(receipt["version"]) is not int or receipt["version"] != 1
                or receipt["revision"] != revision or not isinstance(receipt["proof"], list)
                or not receipt["proof"]):
            raise ValueError(f"invalid parity receipt or source revision: {path}")
        for entry in receipt["proof"]:
            if (not isinstance(entry, dict) or entry.keys() != fields
                    or not all(isinstance(value, str) and value.strip() for value in entry.values())):
                raise ValueError(f"invalid parity proof record: {path}")
            contract = report["contracts"].get(entry["contract"])
            language, kind = entry["language"], entry["kind"]
            binding = contract and contract["bindings"].get(language)
            expected = binding and kind in subjects and binding.get(subjects[kind])
            if not expected or binding["public_api"] != "present" or entry["subject"] != expected:
                raise ValueError(f"parity proof has no matching public API and subject: "
                                 f"{entry['contract']} {language} {kind}")
            key = (entry["contract"], language, kind, entry["scope"])
            if key in seen:
                raise ValueError(f"duplicate parity proof scope: {key}")
            seen.add(key)
            relative = Path(entry["artifact"])
            artifact = (location.parent / relative).resolve()
            if relative.is_absolute() or not artifact.is_relative_to(location.parent) or not artifact.is_file():
                raise ValueError(f"parity proof artifact must be a file beside its receipt: {entry['artifact']}")
            if artifact not in hashes:
                with artifact.open("rb") as stream:
                    hashes[artifact] = hashlib.file_digest(stream, "sha256").hexdigest()
            if hashes[artifact] != entry["sha256"]:
                raise ValueError(f"parity proof artifact digest differs: {entry['artifact']}")
            accepted.append((contract, binding, {
                **entry, "receipt": path.name, "receipt_sha256": receipt_digest,
            }))
    for contract, binding, entry in accepted:
        kind = entry["kind"]
        if binding[kind] == "unrecorded":
            report["summary_by_layer"][entry["language"]][contract["layer"]][kind] += 1
        binding[kind] = "recorded"
        binding.setdefault("evidence", []).append(entry)
    report["evidence_revision"] = revision
    return len(accepted)


def audit(rustdoc, settings, site=None, read=lambda _name: None):
    items = inventory(rustdoc, settings, read)
    languages = settings["languages"]
    covered = {name: {} for name in languages}
    for record in settings.get("proof", ()):
        language = record["language"]
        if language not in covered:
            raise ValueError(f"unknown language: {language}")
        for key in ("example", "test"):
            check_source(record[key], f"{language} {key}")
        if record.get("scenario") in {"multi-device", "stateful"} and not (
            record.get("diagram") or record.get("site_diagram")
        ):
            raise ValueError(f"{record['symbol']} needs a scenario diagram")
        for diagram in record.get("diagram", ()):
            if not (ROOT / diagram).is_file():
                raise ValueError(f"missing diagram: {diagram}")
        if not record["symbol"]:
            raise ValueError(f"missing native member: {record}")
        check_manual(record["manual"], site)
        if site is not None:
            for diagram in record.get("site_diagram", ()):
                rendered = (site / diagram).resolve()
                if not rendered.is_relative_to(site.resolve()) or not rendered.is_file():
                    raise ValueError(f"missing rendered scenario diagram: {diagram}")
        claimed_items = record.get("items", [])
        if group := record.get("group"):
            claimed_items = [*claimed_items, *settings["proof_groups"][group]]
        if not claimed_items:
            raise ValueError(f"no inventory items for {record['symbol']}")
        for item in claimed_items:
            if item not in items:
                raise ValueError(f"unknown inventory item: {item}")
            if item in covered[language]:
                raise ValueError(f"duplicate {language} coverage: {item}")
            proof = {key: value for key, value in record.items() if key not in {"language", "items", "group"}}
            if items[item]["family"] == "Archive":
                proof["manual"] = archive_manual(language, item)
                check_manual(proof["manual"], site)
            covered[language][item] = proof
    unavailable = audit_unavailable(items, covered, settings, site)
    return {
        "rustdoc_format": rustdoc["format_version"],
        "items": items,
        "languages": languages,
        "covered": covered,
        "unavailable": unavailable,
        "summary": coverage_summary(items, covered, unavailable),
        "parity": parity_inventory(items, settings, site),
    }


def check_rest_requests(path, items):
    requests = json.loads(path.read_text())
    if not isinstance(requests, list) or not all(isinstance(item, str) for item in requests):
        raise ValueError("the REST request report must contain a list of inventory keys")
    expected = {key for key, item in items.items()
                if item["family"] == "iControl REST" and item.get("driver") == "inspection"}
    actual = set(requests)
    if actual != expected or len(requests) != len(actual):
        missing = sorted(expected - actual)
        extra = sorted(actual - expected)
        raise ValueError(f"REST request report drift: missing {missing[:5]}, extra {extra[:5]}, "
                         f"duplicates {len(requests) - len(actual)}")
    return sorted(actual)


def check_rest_https_reports(paths, items, settings):
    no_carrier = {
        record["language"] for record in settings.get("unavailable", ())
        if record["family"] == "iControl REST" and "items" not in record
    }
    runtimes = settings["rest_https_runtimes"]
    pending = settings.get("rest_https_pending", {})
    languages = settings["languages"]
    if (pending.keys() - languages.keys() or pending.keys() & (runtimes.keys() | no_carrier)
            or not all(reason.strip() for reason in pending.values())):
        raise ValueError("invalid pending REST HTTPS language")
    if missing := languages.keys() - no_carrier - runtimes.keys() - pending.keys():
        raise ValueError(f"REST HTTPS runtime matrix is missing native languages: {', '.join(sorted(missing))}")
    expected = {}
    for language, names in runtimes.items():
        if language not in settings["languages"] or language in no_carrier or not names:
            raise ValueError(f"invalid REST HTTPS runtime matrix language: {language}")
        for name in names:
            if not name or name in expected:
                raise ValueError(f"duplicate or empty expected REST HTTPS runtime: {name!r}")
            expected[name] = language
    if not expected:
        raise ValueError("the REST HTTPS runtime matrix is empty")
    reports = {}
    for path in paths:
        name = path.stem
        if name in reports:
            raise ValueError(f"duplicate HTTPS request report: {name}")
        reports[name] = check_rest_requests(path, items)
    matrix = {
        name: {"language": language, "verified": name in reports}
        for name, language in sorted(expected.items())
    }
    return reports, matrix


def load_inventory(path, site=None, rest_requests=None, rest_https_requests=()):
    def read(name):
        other = path.with_name(f"{name}.json")
        return json.loads(other.read_text()) if other.is_file() else None

    settings = tomllib.loads(EVIDENCE.read_text())
    data = audit(json.loads(path.read_text()), settings, site, read)
    if rest_requests is not None:
        data["rest_request_transport"] = check_rest_requests(rest_requests, data["items"])
    data["rest_https_transport"], data["rest_https_matrix"] = check_rest_https_reports(
        rest_https_requests, data["items"], settings
    )
    data["rest_https_pending"] = settings.get("rest_https_pending", {})
    return data


def report_rest_https(reports, matrix, pending=None):
    for runtime, keys in sorted(reports.items()):
        label = runtime if runtime in matrix else f"{runtime} (supplemental)"
        print(f"{label}: {len(keys)} REST requests through loopback HTTPS")
    missing = [runtime for runtime, result in matrix.items() if not result["verified"]]
    if missing:
        print(f"REST HTTPS reports pending: {', '.join(missing)}")
    for language, reason in sorted((pending or {}).items()):
        print(f"{language}: REST HTTPS matrix qualification open ({reason})")
    return missing


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rustdoc", type=Path, nargs="?")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--parity-source", action="store_true",
                        help="verify the reviewed parity entries without a Rustdoc build")
    parser.add_argument("--parity-evidence", type=Path, action="append", default=[],
                        help="attach an exact-revision proof receipt (repeatable)")
    parser.add_argument("--parity-revision", help="full source revision evaluated by the proof receipts")
    parser.add_argument("--site", type=Path, help="verify the native documentation targets")
    parser.add_argument("--rest-requests", type=Path, help="verify the scripted Rust REST request report")
    parser.add_argument("--rest-https-requests", type=Path, action="append", default=[],
                        help="verify a named runtime report from the loopback HTTPS fixture (repeatable)")
    parser.add_argument("--require-complete", action="store_true",
                        help="fail if any item lacks native coverage or documented driver unavailability")
    parser.add_argument("--require-rest-https-matrix", action="store_true",
                        help="fail if any configured REST HTTPS runtime report is missing")
    args = parser.parse_args()
    if bool(args.parity_evidence) != bool(args.parity_revision):
        parser.error("--parity-evidence and --parity-revision must be used together")
    if args.parity_evidence and not (args.parity_source or args.rustdoc):
        parser.error("supply --parity-source or Rustdoc JSON for parity evidence")
    if args.parity_source:
        if any((args.rustdoc, args.rest_requests, args.rest_https_requests,
                args.require_complete, args.require_rest_https_matrix)):
            parser.error("--parity-source checks reviewed source entries only")
        settings = tomllib.loads(EVIDENCE.read_text())
        result = parity_inventory({}, settings, args.site)
        result["rust_operations"] = None
        if args.parity_evidence:
            count = add_parity_evidence(result, args.parity_evidence, args.parity_revision)
            print(f"Recorded {count} scoped parity proofs for {args.parity_revision}")
        if args.out:
            args.out.parent.mkdir(parents=True, exist_ok=True)
            args.out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
        print(f"Verified sources for {len(result['contracts'])} reviewed parity contracts")
        return
    if args.rustdoc is None:
        if not args.require_rest_https_matrix or any((args.out, args.site, args.rest_requests, args.require_complete)):
            parser.error("supply rustdoc JSON for the API inventory, or check only --require-rest-https-matrix")
        settings = tomllib.loads(EVIDENCE.read_text())
        reports, matrix = check_rest_https_reports(args.rest_https_requests, rest_inventory(), settings)
        if report_rest_https(reports, matrix, settings.get("rest_https_pending")):
            raise SystemExit(1)
        return
    result = load_inventory(args.rustdoc, args.site, args.rest_requests, args.rest_https_requests)
    if args.parity_evidence:
        add_parity_evidence(result["parity"], args.parity_evidence, args.parity_revision)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    totals = Counter(item["family"] for item in result["items"].values())
    for family, count in sorted(totals.items()):
        print(f"{family}: {count}")
    if "rest_request_transport" in result:
        print(f"Rust REST requests through the scripted transport: {len(result['rest_request_transport'])}")
    missing_https = report_rest_https(
        result["rest_https_transport"], result["rest_https_matrix"], result.get("rest_https_pending")
    )
    incomplete = False
    for language, families in result["summary"].items():
        covered = sum(counters["covered"] for counters in families.values())
        unavailable = sum(counters["unavailable"] for counters in families.values())
        unrecorded = sum(counters["unrecorded"] for counters in families.values())
        print(f"{language}: {covered} covered, {unavailable} documented unavailable, {unrecorded} unrecorded")
        incomplete |= unrecorded != 0
    parity = result.get("parity", {})
    if operations := parity.get("rust_operations"):
        print(f"Rust callable export paths: {operations['total']}, "
              f"{operations['matched']} matched to parity contracts, {operations['unmatched']} unmatched")
        for layer, counts in operations["by_layer"].items():
            print(f"  {layer}: {counts['unmatched']} unmatched of {counts['total']}")
        if unresolved := operations["unresolved_reexports"]:
            print(f"Rust re-exports with no resolved item kind: {len(unresolved)}")
    for language, layers in parity.get("summary_by_layer", {}).items():
        if not any(counts["public_api"] or counts["open_api"] for counts in layers.values()):
            continue
        print(f"{language} parity (reviewed contracts only):")
        for layer, counts in sorted(layers.items()):
            print(f"  {layer}: {counts['public_api']}/{counts['contracts']} public API, "
                  f"{counts['open_api']} open API gaps, "
                  f"{counts['fixture_source']} fixture sources, {counts['installed']} installed, "
                  f"{counts['connected']} connected, {counts['published_docs']} published docs")
    if unmatched := [key for key, row in parity.get("contracts", {}).items()
                     if row["rust_inventory"] == "not enumerated"]:
        print(f"Parity Rust exports awaiting inventory reconciliation: {', '.join(unmatched)}")
    for entry in result["unavailable"]:
        print(f"{entry['language']} {entry['family']}: {entry['items']} unavailable ({entry['reason']})")
    if (args.require_complete and incomplete) or (args.require_rest_https_matrix and missing_https):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
