#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Checks what a program gets for each failure of its own exchange: fixtures/errors/matrix.json.

Usage: test_error_matrix.py LANGUAGE -- COMMAND...

The command reads one case a line on standard input, with tabs between the fields:

    CASE  apply|skip  STATUS  BODY

It gives each request to a new fixture device, except the request that fails: the
`PATCH` that commits a `rest-transaction` case, or each read of the pool in a `rest-read`
case. With `apply`, the device handles that request too. Then the exchange answers with
STATUS and BODY, or fails if STATUS is 0.

The command prints one line for each case: CASE, a tab, then `field=value` with a tab
between them. The fields are `sends` and `result`, and for a transaction `applied` and
`state`. A result in doubt also has `recovered` and `recovered_state`, after a recovery. A
result is `committed`, `absent`, or `kind,class,code,delivery,retry,retryable` of the error.

A failure before the send and a limit of the wait are not here. An exchange of the program
cannot report the first, and the second is the native timeout of the language.
"""

import json
import pathlib
import subprocess
import sys

TABLE = pathlib.Path(__file__).resolve().parents[2] / "fixtures/errors/matrix.json"
ROUTES = ("rest-transaction", "rest-read")
LOST = {"lost-before-apply": "skip", "lost-after-apply": "apply"}
# The library does not know how an exchange of the program failed, only that it did.
RAISED = {"bigip.driver.failed", "bigip.driver.raised"}
# The message of a 400 to a write that takes longer than the REST service waits.
SLOW = "remoteSender:192.0.2.1, method:PATCH "

# A read goes again after a 429 for at most 30 s: after 1, 2, 4, 8 and 8 s, each 20 % more or
# less. The table has the tries of a shorter limit, which a binding cannot set.
LIMITED = {"rest-read/status-429": {"6", "7"}}


def request(name: str) -> str | None:
    """The input line of a case, or None if a program's exchange cannot make it."""
    route, failure = name.split("/")
    if route not in ROUTES:
        return None
    if failure in LOST:
        return f"{name}\t{LOST[failure]}\t0\t"
    if not failure.startswith("status-"):
        return None
    status = int(failure.split("-")[1])
    action = "apply" if failure.endswith("-after-apply") else "skip"
    message = SLOW if "-no-reason" in failure else "the fixture refused it"
    body = json.dumps({"code": status, "message": message, "errorStack": []})
    return f"{name}\t{action}\t{status}\t{body}"


def shown(result: dict) -> str:
    if "code" not in result:
        return result["kind"].lower()
    fields = [result[field] for field in ("kind", "class", "code", "delivery", "retry")]
    return ",".join([*fields, str(result["retryable"]).lower()])


def expected(case: dict) -> dict[str, str]:
    # The table names the tries of a read. A commit goes one time on each route.
    out = {"sends": str(case.get("tries", 1)), "result": shown(case["result"])}
    if "state" in case:
        out |= {"applied": str(case["applied"]).lower(), "state": case["state"]}
    if "recovered" in case:
        out |= {"recovered": shown(case["recovered"]["result"]), "recovered_state": case["recovered"]["state"]}
    return out


def given(name: str, fields: list[str]) -> dict[str, str]:
    out = dict(field.split("=", 1) for field in fields)
    if name.split("/")[1] in LOST:
        for field in ("result", "recovered"):
            for code in RAISED:
                if field in out:
                    out[field] = out[field].replace(code, "bigip.transport.lost-reply")
    return out


def main() -> int:
    language = sys.argv[1]
    command = sys.argv[sys.argv.index("--") + 1 :]
    cases = {case["case"]: case for case in json.loads(TABLE.read_text())["cases"] if request(case["case"])}
    lines = "".join(f"{request(name)}\n" for name in cases)
    result = subprocess.run(command, input=lines, capture_output=True, text=True, check=False, timeout=300)
    if result.returncode:
        print(result.stdout + result.stderr, file=sys.stderr)
        print(f"{language}: the command failed with {result.returncode}", file=sys.stderr)
        return 1
    rows = {name: fields for name, *fields in (line.split("\t") for line in result.stdout.splitlines() if line)}
    failures = [f"{name}: not a case of the table" for name in rows.keys() - cases.keys()]
    for name, case in cases.items():
        want, got = expected(case), given(name, rows.get(name, []))
        if got.get("sends") in LIMITED.get(name, ()):
            want["sends"] = got["sends"]
        failures += [
            f"{name}: {field} is {got.get(field)!r}, not {want.get(field)!r}"
            for field in sorted(want.keys() | got.keys())
            if want.get(field) != got.get(field)
        ]
    for failure in failures:
        print(f"{language}: {failure}", file=sys.stderr)
    if failures:
        return 1
    print(f"{language}: {len(cases)} failures of an exchange agree")
    return 0


if __name__ == "__main__":
    sys.exit(main())
