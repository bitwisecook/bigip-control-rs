# SPDX-License-Identifier: MIT

"""Check local route inventories against the published catalogue."""

import argparse
from collections import defaultdict
import csv
from pathlib import Path
import re
from urllib.parse import urlsplit

from wrapper_catalogue import rest_routes, route_methods

INPUTS = {
    "advertised-links.tsv": ("path", ()),
    "documented-open.tsv": ("path_template", ("documented_methods",)),
    "dynamic-templates.tsv": (
        "path_template", ("documented_methods", "advertised_methods", "exercised_methods"),
    ),
}
PARAMETER = re.compile(r"<[^<>/]+>|\{[^{}\/]+\}")


def template_key(path):
    return PARAMETER.sub("{}", path)


def path_pattern(template):
    return re.compile("[^/]+".join(map(re.escape, PARAMETER.split(template))))


def read_inventory(source):
    path_column, method_columns = INPUTS[source.name]
    with source.open(newline="", encoding="utf-8") as file:
        rows = csv.DictReader(file, delimiter="\t")
        if not {path_column, *method_columns} <= set(rows.fieldnames or ()):
            raise ValueError(f"{source.name}: inventory columns are missing")
        references = defaultdict(set)
        unknown = set()
        for row in rows:
            path = urlsplit(row[path_column]).path
            if not path.startswith("/mgmt/"):
                raise ValueError(f"{source.name}: expected a management route")
            methods = references[path]
            for column in method_columns:
                tokens = set(re.split(r"[,;\s]+", row[column])) - {"", "-"}
                if "unknown" in tokens:
                    unknown.add(path)
                    tokens.remove("unknown")
                if any(not re.fullmatch(r"[A-Z][A-Z0-9-]*", token) for token in tokens):
                    raise ValueError(f"{source.name}: invalid HTTP method column")
                methods.update(tokens)
    return references, unknown


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inventory", type=Path, help="directory containing local route TSV files")
    args = parser.parse_args()
    routes = {row["path"]: route_methods(row) for row in rest_routes()}
    shapes = defaultdict(set)
    patterns = []
    for path in routes:
        shapes[template_key(path)].add(path)
        if PARAMETER.search(path):
            patterns.append((path_pattern(path), path))
    sources = sorted(source for source in args.inventory.rglob("*.tsv") if source.name in INPUTS)
    if not sources:
        parser.error("no recognised route inventories found")
    gaps = False
    for source in sources:
        references, unknown = read_inventory(source)
        missing_routes = 0
        missing_methods = 0
        for path, methods in references.items():
            matches = shapes.get(template_key(path), ())
            if not matches and source.name == "advertised-links.tsv":
                matches = [route for pattern, route in patterns if pattern.fullmatch(path)]
            available_methods = set().union(*(routes[match] for match in matches))
            missing_routes += not matches
            missing_methods += len(methods - available_methods)
        print(
            f"{source.relative_to(args.inventory)}: "
            f"{missing_routes}/{len(references)} routes and "
            f"{missing_methods}/{sum(map(len, references.values()))} known method pairs missing, "
            f"{len(unknown)} routes with unspecified methods"
        )
        gaps |= bool(missing_routes or missing_methods)
    if gaps:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
