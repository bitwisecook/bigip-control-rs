# SPDX-License-Identifier: MIT

"""A virtual server read keeps the iRule order. An incomplete response causes an error."""

import argparse
from functools import partial
from http import HTTPStatus
from ipaddress import ip_address
import os
import subprocess

from test_rest_fixture import IDENTITY, TokenHandler, only, serve_https

VIRTUAL = "/Tenant/Apps/frontend"
TARGET = "/mgmt/tm/ltm/virtual/~Tenant~Apps~frontend?expandSubcollections=true"
COMPLETE = {
    "kind": "tm:ltm:virtual:virtualstate",
    "fullPath": VIRTUAL,
    "generation": 9,
    "destination": "/Tenant/Apps/[2001:db8::1%0]:0",
    "pool": "/Tenant/Apps/backend",
    "rules": ["/Tenant/Apps/second", "/Common/first"],
}
REVISION = "machineId:sdk-fixture:21.1.0:0.0.26:9"


class VirtualHandler(TokenHandler):
    def __init__(self, response, requests, *args):
        self.response = response
        super().__init__(requests, *args)

    def do_GET(self):
        if not self.authenticated():
            self.send(HTTPStatus.UNAUTHORIZED)
            return
        if self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
            return
        self.requests.append(self.path)
        if self.path == TARGET:
            self.send(HTTPStatus.OK, self.response)
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected virtual request"})


def canonical_address(output):
    address, space, fields = output.partition(" ")
    try:
        return f"{ip_address(address)}{space}{fields}"
    except ValueError:
        return output


def verify(command, response, expected, loaded):
    requests = []
    with serve_https(partial(VirtualHandler, response, requests)) as port:
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        result = subprocess.run([*command, VIRTUAL], env=env, encoding="utf-8", capture_output=True, timeout=60, check=False)
    output = canonical_address(result.stdout) if expected is not None else result.stdout
    success = (result.returncode != 0 and not result.stdout) if expected is None else (
        result.returncode == 0 and output == expected
    )
    if not only(requests, TARGET, loaded) or not success:
        raise SystemExit(f"virtual fixture returned {result.stdout!r} {result.stderr!r} for {requests!r}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--loaded", action="store_true", help="the client reads a loaded view, whose revision is the generation")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        parser.error("supply the virtual configuration client command")
    revision = "9" if args.loaded else REVISION
    verify(command, COMPLETE, f"2001:db8::1 0 0 {revision}\npool /Tenant/Apps/backend\n"
                              "rule /Tenant/Apps/second\nrule /Common/first\n", args.loaded)
    verify(command, dict(COMPLETE, destination="/Tenant/Apps/192.0.2.1:443", pool=None, rules=[]),
           f"192.0.2.1 - 443 {revision}\npool -\n", args.loaded)
    bare = {key: value for key, value in COMPLETE.items() if key not in ("pool", "rules")}
    verify(command, bare, f"2001:db8::1 0 0 {revision}\npool -\n", args.loaded)
    without = {field: {key: value for key, value in COMPLETE.items() if key != field} for field in ("destination", "generation")}
    verify(command, without["destination"], None, args.loaded)
    # A loaded view has no revision for an object without a generation.
    verify(command, without["generation"], "2001:db8::1 0 0 -\npool /Tenant/Apps/backend\n"
           "rule /Tenant/Apps/second\nrule /Common/first\n" if args.loaded else None, args.loaded)
    # REST does not tell the folder of a short name, so the iRules are not readable.
    verify(command, dict(COMPLETE, rules=["unqualified"]), None, args.loaded)
    verify(command, dict(COMPLETE, fullPath="/Tenant/Apps/other"), None, args.loaded)
