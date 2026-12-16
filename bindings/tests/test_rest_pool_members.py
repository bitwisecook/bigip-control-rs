# SPDX-License-Identifier: MIT

"""A pool read follows each page. It fails if the pages are not complete or the pool changes."""

import argparse
from functools import partial
from http import HTTPStatus
from ipaddress import ip_address
import os
import re
import subprocess

from test_rest_fixture import AUTHORIZATION, IDENTITY, Handler, serve_https

POOL = "/Tenant/Apps/backend"
POOL_ROUTE = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend"
MEMBERS = f"{POOL_ROUTE}/members"
CONTINUATION = f"{MEMBERS}?$skip=1"
KIND = "tm:ltm:pool:members:memberscollectionstate"
ROWS = (
    {"fullPath": "/Tenant/Apps/front:0", "address": "2001:db8::1%0"},
    {"fullPath": "/Tenant/Apps/pending:443"},
    {"fullPath": "/Common/192.0.2.10%7:443"},
)
EXPECTED = (
    "/Tenant/Apps/front:0 2001:db8::1 0 0\n"
    "/Tenant/Apps/pending:443 -\n"
    "/Common/192.0.2.10%7:443 192.0.2.10 7 443\n"
)


def canonical_members(output):
    lines = []
    for line in output.splitlines(keepends=True):
        fields = line.rstrip("\n").split(" ")
        if len(fields) == 4:
            try:
                fields[1] = str(ip_address(fields[1]))
            except ValueError:
                return None
        lines.append(" ".join(fields) + ("\n" if line.endswith("\n") else ""))
    return "".join(lines)


class PoolHandler(Handler):
    def __init__(self, mode, requests, *args):
        self.mode = mode
        super().__init__(requests, *args)

    def do_GET(self):
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
            return
        if self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
            return

        self.requests.append(self.path)
        if self.path == POOL_ROUTE and self.mode in {"configuration", "changed"}:
            generation = 16 if self.mode == "changed" and CONTINUATION in self.requests else 15
            self.send(HTTPStatus.OK, {
                "kind": "tm:ltm:pool:poolstate", "fullPath": POOL, "generation": generation,
                "monitor": "min 1 of { /Common/tcp /Common/http }",
            })
        elif self.path == MEMBERS and self.mode == "partial":
            self.send(HTTPStatus.OK, {"kind": KIND, "items": list(ROWS[:1]), "totalItems": 3})
        elif self.path == MEMBERS and self.mode == "unpaged":
            self.send(HTTPStatus.OK, {"kind": KIND, "items": list(ROWS)})
        elif self.path == MEMBERS and self.mode == "no items":
            self.send(HTTPStatus.OK, {"kind": KIND})
        elif self.path == MEMBERS and self.mode == "empty":
            self.send(HTTPStatus.OK, {
                "kind": KIND, "items": [], "startIndex": 1, "itemsPerPage": 0, "totalItems": 0,
            })
        elif self.path == MEMBERS:
            self.send(HTTPStatus.OK, {
                "kind": KIND, "items": list(ROWS[:1]), "startIndex": 1, "itemsPerPage": 1, "totalItems": 3,
                "nextLink": f"https://localhost{CONTINUATION}",
            })
        elif self.path == CONTINUATION:
            self.send(HTTPStatus.OK, {
                "kind": KIND, "items": list(ROWS[1:]), "startIndex": 2, "itemsPerPage": 2, "totalItems": 3,
            })
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected pool member request"})


def verify(command, mode):
    requests = []
    with serve_https(partial(PoolHandler, mode, requests)) as port:
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        arguments = [*command, POOL]
        if mode in {"configuration", "changed"}:
            arguments.append("--with-monitor")
        result = subprocess.run(arguments, env=env, encoding="utf-8", capture_output=True, timeout=60, check=False)
    if mode in {"configuration", "changed"}:
        success = requests == [POOL_ROUTE, MEMBERS, CONTINUATION, POOL_ROUTE]
        if mode == "changed":
            success = success and result.returncode != 0 and not result.stdout
        else:
            expected = (
                re.escape(EXPECTED + "policy at_least:1\n")
                + r"revision machineId:sdk-fixture:21\.1\.0:0\.0\.26:15/"
                + r"machineId:sdk-fixture:21\.1\.0:0\.0\.26:[0-9a-f]{64}\n"
                + re.escape("monitor /Common/tcp\nmonitor /Common/http\n")
            )
            output = canonical_members(result.stdout)
            success = success and result.returncode == 0 and output is not None and re.fullmatch(expected, output) is not None
    elif mode == "partial":
        success = requests == [MEMBERS] and result.returncode != 0 and not result.stdout
    elif mode == "unpaged":
        success = requests == [MEMBERS] and result.returncode == 0 and canonical_members(result.stdout) == EXPECTED
    elif mode in {"empty", "no items"}:
        success = requests == [MEMBERS] and result.returncode == 0 and not result.stdout
    else:
        success = requests == [MEMBERS, CONTINUATION] and result.returncode == 0 and canonical_members(result.stdout) == EXPECTED
    if not success:
        raise SystemExit(f"{mode}: pool member fixture returned {result.stdout!r} {result.stderr!r} for {requests!r}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--configuration", action="store_true")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        parser.error("supply the pool member client command")
    verify(command, "paged")
    verify(command, "unpaged")
    verify(command, "empty")
    verify(command, "no items")
    verify(command, "partial")
    if args.configuration:
        verify(command, "configuration")
        verify(command, "changed")
