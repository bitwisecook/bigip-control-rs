# SPDX-License-Identifier: MIT

"""A pool read is one read with the members expanded. It fails if the reply does not state the member list once."""

import argparse
from functools import partial
from http import HTTPStatus
from ipaddress import ip_address
import os
import re
import subprocess

from test_rest_fixture import IDENTITY, TokenHandler, only, serve_https

POOL = "/Tenant/Apps/backend"
POOL_ROUTE = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend"
ROUTE = f"{POOL_ROUTE}?expandSubcollections=true"
KIND = "tm:ltm:pool:poolstate"
ROWS = (
    {"fullPath": "/Tenant/Apps/front:0", "address": "2001:db8::1%0"},
    {"fullPath": "/Tenant/Apps/pending:443"},
    {"fullPath": "/Common/192.0.2.10%7:443"},
)
# The members are a set, so the library gives them in name order.
EXPECTED = (
    "/Common/192.0.2.10%7:443 192.0.2.10 7 443\n"
    "/Tenant/Apps/front:0 2001:db8::1 0 0\n"
    "/Tenant/Apps/pending:443 -\n"
)


def pool(members, monitor=None):
    """The reply to one read of the pool with its members expanded. ``members`` is ``None`` for a reply that leaves
    the list out. BIG-IP leaves out the items of an empty list."""
    reply = {"kind": KIND, "fullPath": POOL, "generation": 15}
    if monitor is not None:
        reply["monitor"] = monitor
    if members is not None:
        reference = {"link": f"https://localhost{POOL_ROUTE}/members", "isSubcollection": True}
        if members:
            reference["items"] = list(members)
        reply["membersReference"] = reference
    return reply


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


REPLIES = {
    "members": pool(ROWS),
    "empty": pool(()),
    "omitted": pool(None),
    "repeated": pool((ROWS[0], ROWS[0])),
    "configuration": pool(ROWS, "min 1 of { /Common/tcp /Common/http }"),
}


class PoolHandler(TokenHandler):
    def __init__(self, mode, requests, *args):
        self.mode = mode
        super().__init__(requests, *args)

    def do_GET(self):
        if not self.authenticated():
            self.send(HTTPStatus.UNAUTHORIZED)
            return
        if self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
            return
        self.requests.append(self.path)
        if self.path == ROUTE:
            self.send(HTTPStatus.OK, REPLIES[self.mode])
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected pool member request"})


def verify(command, mode, loaded=False):
    requests = []
    with serve_https(partial(PoolHandler, mode, requests)) as port:
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        arguments = [*command, POOL]
        if mode == "configuration":
            arguments.append("--with-monitor")
        result = subprocess.run(arguments, env=env, encoding="utf-8", capture_output=True, timeout=60, check=False)
    success = only(requests, ROUTE, loaded)
    if mode == "configuration":
        expected = (
            re.escape(EXPECTED + "policy at_least:1\n")
            + (r"revision 15\n" if loaded else r"revision machineId:sdk-fixture:21\.1\.0:0\.0\.26:15/[0-9a-f]{64}\n")
            + re.escape("monitor /Common/tcp\nmonitor /Common/http\n")
        )
        output = canonical_members(result.stdout)
        success = success and result.returncode == 0 and output is not None and re.fullmatch(expected, output) is not None
    elif mode in {"omitted", "repeated"}:
        # Without one clear statement of the list, the members are not known.
        success = success and result.returncode != 0 and not result.stdout
    elif mode == "empty":
        success = success and result.returncode == 0 and not result.stdout
    else:
        success = success and result.returncode == 0 and canonical_members(result.stdout) == EXPECTED
    if not success:
        raise SystemExit(f"{mode}: pool member fixture returned {result.stdout!r} {result.stderr!r} for {requests!r}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--configuration", action="store_true")
    parser.add_argument("--loaded", action="store_true", help="the client reads a loaded view, whose revision is the generation")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        parser.error("supply the pool member client command")
    for mode in ("members", "empty", "omitted", "repeated"):
        verify(command, mode, args.loaded)
    if args.configuration:
        verify(command, "configuration", args.loaded)
