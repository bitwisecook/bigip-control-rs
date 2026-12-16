# SPDX-License-Identifier: MIT

"""A declared application is read, planned and checked, and no change reaches the device."""

import argparse
from functools import partial
from http import HTTPStatus
import os
import subprocess

from test_rest_fixture import AUTHORIZATION, IDENTITY, Handler, serve_https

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
            self.send(HTTPStatus.OK, BODIES[path])
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected declared fixture GET"})

    def refuse(self):
        self.requests.append((self.command, self.path))
        self.send(HTTPStatus.BAD_REQUEST, {"message": "the fixture accepts no change"})

    do_POST = do_PUT = do_PATCH = do_DELETE = refuse


def run(command, mode, arguments=()):
    requests = []
    with serve_https(partial(DeclaredHandler, mode, requests)) as port:
        env = dict(
            os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
            BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1",
        )
        result = subprocess.run(
            [*command, APPLICATION, *arguments], env=env, capture_output=True, text=True, timeout=60, check=False)
    if any(method != "GET" for method, _ in requests):
        raise SystemExit(f"{mode}: a change reached the device: {requests}")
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
    fails(command, "peer_change", "belongs to another device or build", code("wrong_device"))
    fails(command, "denied", "doesn't have access", code("denied"))


if __name__ == "__main__":
    main()
