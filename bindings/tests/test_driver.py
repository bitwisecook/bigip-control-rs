# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The library reads a pool and writes a secret through the driver of the example, and through no other client."""

from functools import partial
from http import HTTPStatus
import json
import os
import subprocess
import sys

from test_rest_fixture import AUTHORIZATION, IDENTITY, Handler, serve_https
from test_rest_pool_members import KIND, MEMBERS, POOL, ROWS
from test_write_secret import PATH, VALUE

AGENT = "shop-release/1"
MEMBER_LINE = f"{POOL} has {len(ROWS)} members\n"
SUCCESS = f"{MEMBER_LINE}password of ltm monitor http /Common/probe: encrypted\n"


class DriverHandler(Handler):
    """Accepts only the HTTP client of the example. The mode selects what the device does with the change."""

    def __init__(self, mode, requests, *args):
        self.mode = mode
        super().__init__(requests, *args)

    def permitted(self):
        if self.headers.get("Authorization") == AUTHORIZATION and self.headers.get("User-Agent") == AGENT:
            return True
        self.requests.append(f"refused {self.headers.get('User-Agent')}")
        self.send(HTTPStatus.UNAUTHORIZED)
        return False

    def do_GET(self):
        if not self.permitted():
            return
        if self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
        elif self.path == MEMBERS:
            self.requests.append(self.path)
            self.send(HTTPStatus.OK, {"kind": KIND, "items": list(ROWS)},
                      (("Set-Cookie", "a=1"), ("Set-Cookie", "b=2"), ("X-Note", "café")))
        elif self.path == PATH:
            monitor = {"kind": "tm:ltm:monitor:http:httpstate", "name": "probe", "fullPath": "/Common/probe"}
            if self.requests[-1:] != [MEMBERS]:
                monitor["password"] = VALUE if self.mode == "clear" else "$M$ab$sealed"
            self.send(HTTPStatus.OK, monitor)
        else:
            self.send(HTTPStatus.NOT_FOUND, {"code": 404, "message": "unexpected request"})

    def do_PATCH(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if not self.permitted():
            return
        self.requests.append((self.path, self.headers.get("Content-Type"), body))
        if self.mode == "lost":
            self.close_connection = True  # the client gets no answer
        elif self.mode == "refused":
            self.send(HTTPStatus.BAD_REQUEST, {"code": 400, "message": f"{body['password']} is not valid"})
        else:
            self.send(HTTPStatus.OK, {"name": "probe", "password": "$M$ab$sealed"})


def run(command, port, value):
    env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
               BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1",
               NODE_NO_WARNINGS="1")  # Node.js warns about the certificate of the fixture
    env.pop("SHOP_CHECKOUT_PROBE", None)
    if value is not None:
        env["SHOP_CHECKOUT_PROBE"] = value
    result = subprocess.run([*command, POOL, "/Common/probe", "checkout-probe"], env=env, capture_output=True,
                            encoding="utf-8", timeout=120, check=False)
    for secret in ("sentinel", "hunter2", AUTHORIZATION, AUTHORIZATION.split()[1]):
        assert secret not in result.stdout + result.stderr, "the program printed a secret"
    return result


def main():
    command = sys.argv[sys.argv.index("--") + 1:]
    change = (PATH, "application/json", {"password": VALUE})
    for mode, value, reason, sent in (
        ("encrypts", VALUE, None, [change]),
        ("encrypts", None, "not_found", []),
        ("refused", VALUE, "refused", [change]),
        ("clear", VALUE, "not_encrypted", [change]),
        ("lost", VALUE, "uncertain", [change]),
    ):
        requests = []
        with serve_https(partial(DriverHandler, mode, requests)) as port:
            result = run(command, port, value)
        assert requests == [MEMBERS, *sent], f"{mode}: the device got {requests}: {result.stderr!r}"
        if reason is None:
            assert (result.returncode, result.stdout) == (0, SUCCESS), f"{mode}: {result}"
        else:
            assert result.returncode != 0 and result.stdout == MEMBER_LINE, f"{mode}: {result}"
            assert result.stderr.startswith(f"{reason}: "), f"{mode}: {result.stderr!r}"
    result = run(command, port, VALUE)  # the server stopped
    assert result.returncode != 0 and result.stderr and not result.stdout, f"offline: {result}"
    print("The driver of the example sent each request, and the program printed no secret")


if __name__ == "__main__":
    main()
