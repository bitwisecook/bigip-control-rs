#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Checks that the error part of the catalogue lists every error code that the
Rust code raises, with the class that the code gives it.

A code is a string such as "bigip.lock.held" next to a `Class::` in a
`Problem::new` or a similar constructor. A code with a placeholder, such as
"bigip.rest.{status}", matches the record "bigip.rest.*".

With --draft, prints a record for each code that the catalogue does not
list, for a person to review and add.
"""

import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CATALOGUE = ROOT / "catalogue" / "errors.toml"
CODE = re.compile(r'"(bigip\.[a-z0-9_-]+(?:\.[a-z0-9{}_-]+)+)"')
CLASS = re.compile(r"Class::([A-Z][A-Za-z]+)")
# Helpers that make a problem of one class.
HELPERS = re.compile(r"\b(denied|invalid|blocker|unsupported)\(")
# Helpers that keep the class of what a callback raised.
ANY = re.compile(r"\b(problem_of_raised|secret::problem)\(")
MESSAGE = re.compile(r'^\s*"([^"]*)"')
# Strings with the form of a code that are not error codes.
NOT_CODES = {"bigip.attempts", "bigip.catalogue", "bigip.example"}

KEBAB = re.compile(r"(?<!^)(?=[A-Z])")


def kebab(name: str) -> str:
    return KEBAB.sub("-", name).lower()


def pattern(code: str) -> str:
    return re.sub(r"\{[^}]*\}", "*", code)


MESSAGES: dict[str, str] = {}


def scan() -> dict[str, set[str]]:
    """Each code that the code raises, with the classes next to it."""
    found: dict[str, set[str]] = {}
    for folder in ("crates", "bindings"):
        for path in sorted((ROOT / folder).rglob("*.rs")):
            parts = path.parts
            if "target" in parts or "tests" in parts or path.name in ("tests.rs",):
                continue
            lines = path.read_text().splitlines()
            in_tests = False
            for number, line in enumerate(lines):
                if line.strip() == "#[cfg(test)]":
                    in_tests = True
                if in_tests:
                    continue
                for match in CODE.finditer(line):
                    code = pattern(match.group(1))
                    if code in NOT_CODES:
                        continue
                    window = "\n".join(lines[max(0, number - 3) : number + 2])
                    classes = {kebab(c) for c in CLASS.findall(window)}
                    if not classes:
                        near = "\n".join(lines[max(0, number - 2) : number + 1])
                        helpers = HELPERS.findall(near)
                        classes = {"invalid" if h == "blocker" else h for h in helpers}
                        if not classes and ANY.search(near):
                            classes = {"any"}
                    found.setdefault(code, set()).update(classes)
                    following = lines[number + 1] if number + 1 < len(lines) else ""
                    text = MESSAGE.match(following)
                    if text and code not in MESSAGES:
                        MESSAGES[code] = text.group(1)
    return found


def records() -> dict[str, dict]:
    data = tomllib.loads(CATALOGUE.read_text())
    return {
        r["id"]: r.get("facts", {})
        for r in data.get("record", [])
        if r.get("part") == "errors" and r.get("record") == "code"
    }


def main() -> int:
    found = scan()
    listed = records()
    problems = []
    missing = sorted(code for code in found if code not in listed)
    for code in missing:
        problems.append(f"not in the catalogue: {code}")
    for code, classes in sorted(found.items()):
        facts = listed.get(code)
        if facts is None or not classes:
            continue
        if facts.get("class") not in classes and "any" not in (facts.get("class"), *classes):
            problems.append(
                f"{code}: the catalogue says {facts.get('class')}, the code says {sorted(classes)}"
            )
    for code in sorted(set(listed) - set(found)):
        if not listed[code].get("raised-by"):
            problems.append(f"in the catalogue, not raised: {code}")
    if "--draft" in sys.argv:
        advice = {
            "stale": "refresh",
            "conflict": "refresh",
            "unavailable": "after-delay",
            "exhausted": "after-delay",
            "integrity": "operator-action",
            "internal": "operator-action",
        }
        for code in missing:
            classes = sorted(found[code])
            klass = classes[0] if len(classes) == 1 else "any"
            template = MESSAGES.get(code, "").replace('"', "'")
            print("[[record]]")
            print('part = "errors"')
            print('record = "code"')
            print(f'id = "{code}"')
            print(
                f'facts = {{ class = "{klass}", advice = "{advice.get(klass, "never")}", '
                f'template = "{template}" }}'
            )
            print()
        return 0
    for problem in problems:
        print(problem)
    if problems:
        return 1
    print(f"ok: {len(found)} codes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
