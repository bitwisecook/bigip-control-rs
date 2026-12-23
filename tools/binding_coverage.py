# SPDX-License-Identifier: MIT

"""Inventory the public management contract and audit explicit binding coverage."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import tomllib

from binding_catalogue import ROOT, TMSH_READS, rest_routes, route_methods, tmsh_topics

EVIDENCE = ROOT / "bindings/coverage.toml"
PROTOCOL = tuple(ROOT / "bindings/protocol/src" / name for name in ("lib.rs", "adaptor/operations.rs"))
SAFE_INSPECTION = {"GET", "HEAD", "OPTIONS"}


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
    if site is not None:
        path, _, anchor = manual.partition("#")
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
    if missing := set(settings["languages"]) - no_carrier - runtimes.keys():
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
    return data


def report_rest_https(reports, matrix):
    for runtime, keys in sorted(reports.items()):
        label = runtime if runtime in matrix else f"{runtime} (supplemental)"
        print(f"{label}: {len(keys)} REST requests through loopback HTTPS")
    missing = [runtime for runtime, result in matrix.items() if not result["verified"]]
    if missing:
        print(f"REST HTTPS reports pending: {', '.join(missing)}")
    return missing


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rustdoc", type=Path, nargs="?")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--site", type=Path, help="verify the native documentation targets")
    parser.add_argument("--rest-requests", type=Path, help="verify the scripted Rust REST request report")
    parser.add_argument("--rest-https-requests", type=Path, action="append", default=[],
                        help="verify a named runtime report from the loopback HTTPS fixture (repeatable)")
    parser.add_argument("--require-complete", action="store_true",
                        help="fail if any item lacks native coverage or documented driver unavailability")
    parser.add_argument("--require-rest-https-matrix", action="store_true",
                        help="fail if any configured REST HTTPS runtime report is missing")
    args = parser.parse_args()
    if args.rustdoc is None:
        if not args.require_rest_https_matrix or any((args.out, args.site, args.rest_requests, args.require_complete)):
            parser.error("supply rustdoc JSON for the API inventory, or check only --require-rest-https-matrix")
        settings = tomllib.loads(EVIDENCE.read_text())
        reports, matrix = check_rest_https_reports(args.rest_https_requests, rest_inventory(), settings)
        if report_rest_https(reports, matrix):
            raise SystemExit(1)
        return
    result = load_inventory(args.rustdoc, args.site, args.rest_requests, args.rest_https_requests)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    totals = Counter(item["family"] for item in result["items"].values())
    for family, count in sorted(totals.items()):
        print(f"{family}: {count}")
    if "rest_request_transport" in result:
        print(f"Rust REST requests through the scripted transport: {len(result['rest_request_transport'])}")
    missing_https = report_rest_https(result["rest_https_transport"], result["rest_https_matrix"])
    incomplete = False
    for language, families in result["summary"].items():
        covered = sum(counters["covered"] for counters in families.values())
        unavailable = sum(counters["unavailable"] for counters in families.values())
        unrecorded = sum(counters["unrecorded"] for counters in families.values())
        print(f"{language}: {covered} covered, {unavailable} documented unavailable, {unrecorded} unrecorded")
        incomplete |= unrecorded != 0
    for entry in result["unavailable"]:
        print(f"{entry['language']} {entry['family']}: {entry['items']} unavailable ({entry['reason']})")
    if (args.require_complete and incomplete) or (args.require_rest_https_matrix and missing_https):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
