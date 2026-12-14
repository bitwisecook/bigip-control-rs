#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Refresh field metadata from the public F5 iControl REST property tables."""

from concurrent.futures import ThreadPoolExecutor
import gzip
from html.parser import HTMLParser
import json
from pathlib import Path
import re
from urllib.parse import urldefrag
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parents[2]
CATALOGUE = ROOT / "rust/tcl-bigip-rest/data/v21-routes.json"
OUTPUT = ROOT / "docs/reference/rest-property-metadata.json.gz"
REFERENCE = re.compile(r"https://clouddocs\.f5\.com/api/icontrol-rest/APIRef_[\w.-]+\.html")
COLUMNS = ["Name", "Type", "Default Value", "Required", "Access", "Description"]


class PropertyTables(HTMLParser):
    def __init__(self):
        super().__init__()
        self.properties = []
        self.table_depth = 0
        self.property_table = False
        self.heading = False
        self.row = None
        self.cell = None

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            self.table_depth += 1
        elif self.table_depth == 1 and tag == "tr":
            self.row = []
            self.heading = False
        elif self.row is not None and tag in {"td", "th"}:
            self.cell = []
            self.heading |= tag == "th"

    def handle_data(self, data):
        if self.cell is not None:
            self.cell.append(data)

    def handle_endtag(self, tag):
        if tag in {"td", "th"} and self.cell is not None:
            self.row.append(" ".join("".join(self.cell).split()))
            self.cell = None
        elif tag == "tr" and self.row is not None:
            if self.heading:
                self.property_table = self.row == COLUMNS
            elif self.property_table and len(self.row) == len(COLUMNS) and self.row[0]:
                self.properties.append(self.row[:-1])
            self.row = None
        elif tag == "table" and self.table_depth:
            self.table_depth -= 1
            if self.table_depth == 0:
                self.property_table = False


def fetch(url):
    try:
        with urlopen(url, timeout=12) as result:
            if not REFERENCE.fullmatch(result.url):
                return url, None
            parser = PropertyTables()
            parser.feed(result.read().decode("utf-8"))
            if parser.properties:
                return url, parser.properties
    except (OSError, UnicodeError):
        pass
    return url, None


def main():
    routes = json.loads(CATALOGUE.read_text())["routes"]
    urls = {urldefrag(item["source"]).url for route in routes for item in route.get("vendor", [])}
    urls = sorted(url for url in urls if REFERENCE.fullmatch(url))
    with ThreadPoolExecutor(max_workers=12) as executor:
        tables = {url: rows for url, rows in executor.map(fetch, urls) if rows}
    previous = json.loads(gzip.decompress(OUTPUT.read_bytes())) if OUTPUT.exists() else {}
    output = dict(sorted({**{url: rows for url, rows in previous.items() if url in urls}, **tables}.items()))
    if not output:
        raise SystemExit("No public property tables were retrieved")
    OUTPUT.write_bytes(gzip.compress(json.dumps(output, separators=(",", ":"), ensure_ascii=False).encode(), mtime=0))
    print(f"Recorded field metadata for {len(output)} of {len(urls)} public reference pages")


if __name__ == "__main__":
    main()
