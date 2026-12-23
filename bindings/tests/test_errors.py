#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Checks the errors of one binding against the shared table: errors.json.

Usage: test_errors.py LANGUAGE -- COMMAND...

The command reads one case a line on standard input: the name, a tab and the
record. It prints one JSON line for each case with the fields that the
binding gives. Each field that it prints must agree with the table. With
"builtin", it prints the built-in types of the table for its language that
the error is an instance of; with "never", those of the never list.
"""

import json
import pathlib
import subprocess
import sys

TABLE = pathlib.Path(__file__).with_name("errors.json")

# The errno of each class, as errors.md "Built-in base types" gives the meaning.
ERRNO = {
    "invalid": "EINVAL",
    "missing-input": "EINVAL",
    "unsupported": "ENOTSUP",
    "unauthenticated": "EACCES",
    "denied": "EACCES",
    "not-found": "ENOENT",
    "conflict": "EEXIST",
    "exhausted": "EAGAIN",
    "cancelled": "ECANCELED",
}


def expected(case: dict) -> dict:
    record = case["record"]
    out = {
        "type": case["type"],
        "code": record["code"],
        "class": record["class"],
        "retry": record["retry"]["advice"],
        "retry_after": record["retry"]["seconds"],
        "delivery": record["delivery"],
        "retryable": case["retryable"],
        "in_doubt": record["kind"] == "in-doubt",
        "device": (record["device"] or {}).get("authority"),
        "source": record["source"],
        "operation": (record["operation"] or {}).get("name"),
        "attempts": len(record["attempts"]),
        "cause": (record["cause"] or {}).get("code"),
        "outcomes": [
            [name, error and error["code"], bool(error and error["retryable"])] for name, error in record.get("outcomes", [])
        ],
    }
    code = record["code"]
    # An error in doubt or a partial error gives no errno: errors.md "C".
    if record["kind"] in ("in-doubt", "partial"):
        out["errno"] = None
    elif record["class"] == "unavailable":
        out["errno"] = {"refused": "ECONNREFUSED", "no-reply": "ETIMEDOUT"}.get(code.rsplit(".", 1)[-1], "ECONNRESET")
    else:
        out["errno"] = ERRNO.get(record["class"])
    return out


def main() -> int:
    language = sys.argv[1]
    command = sys.argv[sys.argv.index("--") + 1 :]
    cases = json.loads(TABLE.read_text())["cases"]
    lines = "".join(f"{c['name']}\t{json.dumps(c['record'], separators=(',', ':'))}\n" for c in cases)
    result = subprocess.run(command, input=lines, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        print(result.stdout + result.stderr, file=sys.stderr)
        print(f"{language}: the command failed with {result.returncode}", file=sys.stderr)
        return 1
    given = {}
    for line in result.stdout.splitlines():
        if line.strip():
            item = json.loads(line)
            given[item.pop("name")] = item
    failures = []
    for case in cases:
        name = case["name"]
        if name not in given:
            failures.append(f"{name}: no result")
            continue
        want = expected(case)
        for field, value in given[name].items():
            if field == "builtin":
                missing = set(case["builtin"].get(language) or []) - set(value)
                if isinstance(case["builtin"].get(language), str):
                    missing = {case["builtin"][language]} - set(value)
                if missing:
                    failures.append(f"{name}: not an instance of {sorted(missing)}")
            elif field == "never":
                if value:
                    failures.append(f"{name}: an instance of {value}, which it must never be")
            elif field in want and want[field] != value:
                failures.append(f"{name}: {field} is {value!r}, not {want[field]!r}")
    for failure in failures:
        print(f"{language}: {failure}", file=sys.stderr)
    if failures:
        return 1
    print(f"{language}: {len(cases)} error fixtures agree")
    return 0


if __name__ == "__main__":
    sys.exit(main())
