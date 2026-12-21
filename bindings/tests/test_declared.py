# SPDX-License-Identifier: MIT

"""Read, plan and check a declared application over loopback HTTPS."""

import argparse
from functools import partial
from http import HTTPStatus
import json
import os
import subprocess

from test_rest_fixture import IDENTITY, TokenHandler, serve_https

APPLICATION = "/Common/shop"
LIST = "/mgmt/shared/declarative/app-service"
ITEM = f"{LIST}/~Common~shop"
DEVICES = "/mgmt/tm/cm/device"
POOL = {
    "kind": "tm:ltm:pool:poolstate", "name": "web", "partition": "Common", "subPath": "shop",
    "fullPath": "/Common/shop/web", "description": "changed on the device",
    "members": [{"name": "192.0.2.10:80", "address": "192.0.2.10"}],
}
BODIES = {
    **IDENTITY,
    LIST: [{"name": APPLICATION, "partition": "Common"}],
    ITEM: {
        "name": APPLICATION, "partition": "Common",
        "resources": [{"kind": "tm:ltm:pool", "properties": POOL}],
    },
}
READ = """machineId:sdk-fixture 21.1.0 0.0.26
/Common/shop
tm:ltm:pool /Common/shop/web
tm:ltm:pool web description
ready false
no declarative write is qualified for this device and build
tm:ltm:pool web description
"""


class DeclaredHandler(TokenHandler):
    def __init__(self, mode, requests, *args):
        self.mode = mode
        super().__init__(requests, *args)

    def do_GET(self):
        path = self.path.partition("?")[0]
        self.requests.append(("GET", path))
        if not self.authenticated():
            self.send(HTTPStatus.UNAUTHORIZED)
        elif path == DEVICES and self.mode == "peer_change" and ("GET", LIST) in self.requests:
            self.send(HTTPStatus.OK, {"items": [{"selfDevice": True, "machineId": "other-peer"}]})
        elif path == LIST and self.mode == "denied":
            denied = self.permission_denial()
            self.send(denied, {
                "code": denied, "message": "user doesn't have access to show sys app-service", "apiError": 1,
            })
        elif path in BODIES:
            self.send(HTTPStatus.OK, BODIES[path])
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected declared fixture GET"})

    def refuse(self):
        self.requests.append((self.command, self.path))
        self.send(HTTPStatus.BAD_REQUEST, {"message": "the fixture accepts no change"})

    def do_POST(self):
        if self.path == "/mgmt/shared/authn/login":
            super().do_POST()
        else:
            self.refuse()

    do_PUT = do_PATCH = do_DELETE = refuse


def run(command, mode):
    requests = []
    with serve_https(partial(DeclaredHandler, mode, requests)) as port:
        env = dict(
            os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
            BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1",
        )
        result = subprocess.run(
            [*command, APPLICATION], env=env, capture_output=True, text=True, timeout=60, check=False)
    changes = [request for request in requests if request[0] != "GET"]
    if changes:
        raise SystemExit(f"{mode}: unexpected changes: {changes}")
    return result, {path for _, path in requests}


def fails(command, mode, message, code):
    result, _ = run(command, mode)
    if (result.returncode == 0 or result.stdout or message not in result.stderr
            or (code is not None and not result.stderr.startswith(f"{code}: "))):
        raise SystemExit(f"{mode}: unexpected result {result.stdout!r} {result.stderr!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    codes = parser.add_mutually_exclusive_group()
    codes.add_argument("--check-codes", action="store_true", help="check the codes of direct Declarative API clients")
    codes.add_argument("--taxonomy-codes", action="store_true", help="check the namespaced codes of bridge clients")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the declared example command")

    def code(direct, taxonomy):
        if args.taxonomy_codes:
            return taxonomy
        return direct if args.check_codes else None

    result, paths = run(command, "read")
    if result.returncode != 0 or result.stdout != READ or not {LIST, ITEM} <= paths:
        raise SystemExit(f"read: unexpected result {result.stdout!r} {result.stderr!r} {paths}")
    fails(command, "peer_change", "belongs to another device or build", code("wrong_device", "bigip.device.identity-changed"))
    fails(command, "denied", "doesn't have access", code("denied", "bigip.protocol.denied"))


if __name__ == "__main__":
    main()
