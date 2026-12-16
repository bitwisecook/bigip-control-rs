# SPDX-License-Identifier: MIT

"""A declared application is read, planned and checked. A change goes only to a qualified build."""

import argparse
from functools import partial
from http import HTTPStatus
import json
import os
import subprocess

from test_rest_fixture import AUTHORIZATION, IDENTITY, Handler, serve_https

APPLICATION = "/Common/shop"
LIST = "/mgmt/shared/declarative/app-service"
ITEM = f"{LIST}/~Common~shop"
DEVICES = "/mgmt/tm/cm/device"
VERSION = "/mgmt/tm/sys/version"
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
QUALIFIED = {"entries": {"version": {"nestedStats": {"entries": {
    "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
}}}}}
# Each language prints its own value for this action.
REPLACE = ("replace", '"replace"', "REPLACE", "2")
READ = """machineId:sdk-fixture 21.1.0 0.0.26
/Common/shop
tm:ltm:pool /Common/shop/web
tm:ltm:pool web description
ready false
no declarative write is qualified for this device and build
tm:ltm:pool web description
"""


class DeclaredHandler(Handler):
    def __init__(self, mode, requests, *args):
        self.mode = mode
        super().__init__(requests, *args)

    def do_GET(self):
        path = self.path.partition("?")[0]
        self.requests.append(("GET", path))
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
        elif path == DEVICES and self.mode == "peer_change" and ("GET", LIST) in self.requests:
            self.send(HTTPStatus.OK, {"items": [{"selfDevice": True, "machineId": "other-peer"}]})
        elif path == LIST and self.mode == "denied":
            self.send(HTTPStatus.UNAUTHORIZED, {
                "code": 401, "message": "user doesn't have access to show sys app-service", "apiError": 1,
            })
        elif path in BODIES:
            self.send(HTTPStatus.OK, self.body(path))
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected declared fixture GET"})

    def body(self, path):
        if self.mode == "qualified" and path == VERSION:
            return QUALIFIED
        if path == ITEM and ("PUT", ITEM) in self.requests:
            return {**BODIES[ITEM], "resources": [
                {"kind": "tm:ltm:pool", "properties": {**POOL, "description": "after"}}]}
        return BODIES[path]

    def do_PUT(self):
        if self.mode != "qualified" or self.path != ITEM or ("PUT", ITEM) in self.requests:
            self.refuse()
            return
        self.requests.append(("PUT", ITEM))
        sent = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        pool = sent["resources"][0]["properties"]
        self.send(*((HTTPStatus.OK, sent) if pool["description"] == "after" else (HTTPStatus.BAD_REQUEST, {})))

    def refuse(self):
        self.requests.append((self.command, self.path))
        self.send(HTTPStatus.BAD_REQUEST, {"message": "the fixture accepts no change"})

    do_POST = do_PATCH = do_DELETE = refuse


def run(command, mode, arguments=()):
    requests = []
    with serve_https(partial(DeclaredHandler, mode, requests)) as port:
        env = dict(
            os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
            BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1",
        )
        result = subprocess.run(
            [*command, APPLICATION, *arguments], env=env, capture_output=True, text=True, timeout=60, check=False)
    changes = [request for request in requests if request[0] != "GET"]
    if changes != ([("PUT", ITEM)] if mode == "qualified" else []):
        raise SystemExit(f"{mode}: unexpected changes: {changes}")
    return result, {path for _, path in requests}


def fails(command, mode, message, code, arguments=()):
    result, _ = run(command, mode, arguments)
    if (result.returncode == 0 or result.stdout or message not in result.stderr
            or (code is not None and not result.stderr.startswith(f"{code}: "))):
        raise SystemExit(f"{mode}: unexpected result {result.stdout!r} {result.stderr!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-codes", action="store_true", help="require the error code at the start of stderr")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the declared example command")

    def code(value):
        return value if args.check_codes else None

    result, paths = run(command, "read")
    if result.returncode != 0 or result.stdout != READ or not {LIST, ITEM} <= paths:
        raise SystemExit(f"read: unexpected result {result.stdout!r} {result.stderr!r} {paths}")
    fails(command, "apply", f"{APPLICATION} was not changed: no declarative write is qualified",
          code("deployment_blocked"), ("--apply",))
    result, _ = run(command, "qualified", ("--apply",))
    if result.returncode != 0 or result.stdout.split() not in [[APPLICATION, action] for action in REPLACE]:
        raise SystemExit(f"qualified: unexpected result {result.stdout!r} {result.stderr!r}")
    fails(command, "peer_change", "belongs to another device or build", code("wrong_device"))
    fails(command, "denied", "doesn't have access", code("denied"))


if __name__ == "__main__":
    main()
