# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Check that a language reads, follows and plans the shared objects like every
other one, from configuration text and over loopback REST."""

import argparse
from difflib import unified_diff
from functools import partial
from http import HTTPStatus
import json
import os
from pathlib import Path
import subprocess
from urllib.parse import parse_qs, urlsplit

from test_rest_fixture import AUTHORIZATION, IDENTITY, Handler, serve_https

OBJECTS = Path(__file__).resolve().parents[2] / "rust/tcl-bigip-rest/tests/fixtures/objects"
COLLECTIONS = json.loads((OBJECTS / "checkout.json").read_text(encoding="utf-8"))
MONITORS = "/mgmt/tm/ltm/monitor"
# Fewer than the client asks for, so every language has to read several pages.
PAGE = 2


class ObjectHandler(Handler):
    def do_GET(self):
        target = urlsplit(self.path)
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
            return
        if target.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[target.path])
            return
        name = target.path.removeprefix("/mgmt/tm/")
        self.requests.append(name)
        if target.path == MONITORS:
            kinds = [name for name in COLLECTIONS if name.startswith("ltm/monitor/")]
            links = [f"https://localhost/mgmt/tm/{kind}?ver=21.1.0" for kind in kinds]
            self.send(HTTPStatus.OK, {"items": [{"reference": {"link": link}} for link in links]})
            return
        query = parse_qs(target.query)
        if name not in COLLECTIONS or query.get("expandSubcollections") != ["true"]:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected object request"})
            return
        skip = int(query["$skip"][0])
        *_, last = name.split("/")
        self.send(HTTPStatus.OK, {
            "kind": f"tm:{name.replace('/', ':')}:{last}collectionstate",
            "totalItems": len(COLLECTIONS[name]),
            "items": COLLECTIONS[name][skip:skip + PAGE],
        })


def run(command, source, update, env=None):
    result = subprocess.run(command, env=env, encoding="utf-8", capture_output=True, timeout=120, check=False)
    if result.returncode:
        raise SystemExit(f"{source}: {result.stderr}")
    path = OBJECTS / f"report.{source}.txt"
    if update:
        path.write_text(result.stdout, encoding="utf-8")
        return
    expected = path.read_text(encoding="utf-8")
    if result.stdout != expected:
        lines = (text.splitlines(keepends=True) for text in (expected, result.stdout))
        raise SystemExit("".join(unified_diff(*lines, str(path), "this language")))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--update", action="store_true", help="write the expected reports. Read the difference")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the command of one language")
    run([*command, str(OBJECTS / "checkout.conf")], "text", args.update)
    requests = []
    with serve_https(partial(ObjectHandler, requests)) as port:
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        run(command, "rest", args.update, env)
    if set(requests) != {*COLLECTIONS, "ltm/monitor"}:
        raise SystemExit(f"rest: unexpected requests {sorted(set(requests))}")


if __name__ == "__main__":
    main()
