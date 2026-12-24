# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The library reads a pool and writes a secret through the driver of the example, and through no other client."""

from functools import partial
from http import HTTPStatus
import json
import os
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

from test_rest_fixture import AUTHORIZATION, IDENTITY, Handler, serve_https
from test_rest_pool_members import POOL, ROUTE, ROWS, pool

AGENT = "shop-release/1"
MEMBER_LINE = f"{POOL} has {len(ROWS)} members\n"
VALUE = "sentinel 'hunter2' é"
PATH = "/mgmt/tm/ltm/monitor/http/~Common~probe"

DEPRECATED = re.compile(
    r"^bigip: \S+ is deprecated: |DeprecationWarning: |: warning: .*deprecated|^\s+warnings\.warn\("
)


def reported(stderr):
    """The error that a program reported, without the warnings for names that go away."""
    lines = stderr.splitlines(keepends=True)
    kept = []
    for index, line in enumerate(lines):
        if DEPRECATED.search(line):
            continue
        # Python prints the source line of a warning after it, indented.
        if index and "DeprecationWarning: " in lines[index - 1] and line.startswith("  "):
            continue
        kept.append(line)
    return "".join(kept)



class DriverHandler(Handler):
    """Accepts only the HTTP client of the example. The mode selects what the device does with the change."""

    def __init__(self, mode, requests, *args, transaction, user_agent=AGENT):
        self.mode = mode
        self.transaction = transaction
        self.user_agent = user_agent
        super().__init__(requests, *args)

    def permitted(self):
        if self.headers.get("Authorization") == AUTHORIZATION and (
            self.user_agent is None or self.headers.get("User-Agent") == self.user_agent
        ):
            return True
        self.requests.append(f"refused {self.headers.get('User-Agent')}")
        self.send(HTTPStatus.UNAUTHORIZED)
        return False

    def do_GET(self):
        if not self.permitted():
            return
        if self.path == "/mgmt/tm/sys/version":
            fields = {"Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}}
            self.send(HTTPStatus.OK, {"entries": {"version": {"nestedStats": {"entries": fields}}}})
        elif self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
        elif self.path == "/mgmt/tm/auth/user/reader":
            self.send(HTTPStatus.OK, {"partitionAccess": [{"name": "all-partitions", "role": "admin"}]})
        elif self.path.startswith("/mgmt/tm/ltm/data-group/internal"):
            fence = self.transaction.get("fence")
            if self.path.startswith("/mgmt/tm/ltm/data-group/internal?"):
                self.send(HTTPStatus.OK, {"items": [] if fence is None else [fence]})
            elif fence and self.path.endswith(f"~{fence['name']}"):
                self.send(HTTPStatus.OK, fence)
            else:
                self.send(HTTPStatus.NOT_FOUND, {"code": 404, "message": "value list not found"})
        elif self.path == "/mgmt/tm/transaction/1":
            self.send(HTTPStatus.OK, {"transId": 1, "state": self.transaction["state"]})
        elif self.path == ROUTE:
            self.requests.append(self.path)
            self.send(HTTPStatus.OK, pool(ROWS),
                      (("Set-Cookie", "a=1"), ("Set-Cookie", "b=2"), ("X-Note", "café")))
        elif self.path in (PATH, f"{PATH}?expandSubcollections=true"):
            monitor = {"kind": "tm:ltm:monitor:http:httpstate", "name": "probe", "fullPath": "/Common/probe"}
            wrote = self.transaction.get("state") == "COMPLETED"
            monitor.update(interval=5, generation=2 if wrote else 1)
            if wrote:
                monitor["password"] = VALUE if self.mode == "clear" else "$M$ab$sealed"
            self.send(HTTPStatus.OK, monitor)
        else:
            self.send(HTTPStatus.NOT_FOUND, {"code": 404, "message": "unexpected request"})

    def do_POST(self):
        if not self.permitted():
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/mgmt/tm/transaction":
            self.transaction["state"] = "STARTED"
            self.send(HTTPStatus.OK, {"transId": 1, "state": "STARTED", "timeoutSeconds": 120})
        elif (self.path == "/mgmt/tm/ltm/data-group/internal"
                and self.headers.get("X-F5-REST-Coordination-Id") == "1"):
            self.transaction["pending_fence"] = {
                **body, "fullPath": f"/{body['partition']}/{body['name']}", "generation": 2,
            }
            self.send(HTTPStatus.OK, {})
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"code": 400, "message": "unexpected POST"})

    def do_DELETE(self):
        if not self.permitted():
            return
        if self.path == "/mgmt/tm/transaction/1":
            self.transaction["state"] = "DELETED"
            self.send(HTTPStatus.OK, {})
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"code": 400, "message": "unexpected DELETE"})

    def do_PATCH(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if not self.permitted():
            return
        if self.path == "/mgmt/tm/transaction/1":
            assert body["state"] == "VALIDATING"
            self.transaction["state"] = "COMPLETED"
            self.transaction["fence"] = self.transaction.get("pending_fence")
            self.send(HTTPStatus.OK, {"transId": 1, "state": "COMPLETED"})
            return
        assert self.path == PATH and self.headers.get("X-F5-REST-Coordination-Id") == "1"
        self.requests.append((self.path, self.headers.get("Content-Type"), body))
        if self.mode == "lost":
            self.close_connection = True  # the client gets no answer
        elif self.mode == "refused":
            self.send(HTTPStatus.BAD_REQUEST, {"code": 400, "message": f"{body['password']} is not valid"})
        else:
            self.send(HTTPStatus.OK, {"name": "probe", "password": "$M$ab$sealed"})


def run(command, port, value, *, cert, journal):
    env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
               BIGIP_REST_PORT=str(port), BIGIP_CA_FILE=str(cert), BIGIP_JOURNAL=journal,
               NODE_EXTRA_CA_CERTS=str(cert))
    env.pop("BIGIP_REST_TEST_INSECURE", None)
    env.pop("SHOP_CHECKOUT_PROBE", None)
    if value is not None:
        env["SHOP_CHECKOUT_PROBE"] = value
    result = subprocess.run([*command, POOL, "/Common/probe", "checkout-probe"], env=env, capture_output=True,
                            encoding="utf-8", timeout=120, check=False)
    for secret in ("sentinel", "hunter2", AUTHORIZATION, AUTHORIZATION.split()[1]):
        assert secret not in result.stdout + result.stderr, "the program printed a secret"
    return result


def main():
    separator = sys.argv.index("--")
    command = sys.argv[separator + 1:]
    change = (PATH, "application/json", {"password": VALUE})
    for mode, value, code, sent in (
        ("encrypts", VALUE, None, [change]),
        ("encrypts", None, "bigip.secret.not-found", []),
        ("encrypts", 'sentinel "hunter2"', "bigip.secret.invalid-value", []),
        ("refused", VALUE, "bigip.rest.400", [change]),
        ("clear", VALUE, "bigip.secret.not-encrypted", [change]),
        ("lost", VALUE, "bigip.driver.failed", [change]),
    ):
        requests = []
        handler = partial(DriverHandler, mode, requests, transaction={})
        with TemporaryDirectory() as journal, serve_https(handler, with_cert=True) as (port, cert):
            result = run(command, port, value, cert=cert, journal=journal)
            if code is None and result.returncode == 0:
                again = run(command, port, None, cert=cert, journal=journal)
                unchanged = f"{MEMBER_LINE}password of ltm monitor http /Common/probe: unchanged\n"
                assert (again.returncode, again.stdout) == (0, unchanged), again
        assert ROUTE in requests, f"{mode}: the pool was not read: {result.stderr!r}"
        assert [request for request in requests if request != ROUTE] == sent, (mode, result.stderr)
        if code is None:
            output = f"{MEMBER_LINE}password of ltm monitor http /Common/probe: committed\n"
            assert (result.returncode, result.stdout) == (0, output), f"{mode}: {result}"
        else:
            assert result.returncode != 0 and result.stdout == MEMBER_LINE, f"{mode}: {result}"
            assert reported(result.stderr).startswith(f"{code}: "), f"{mode}: {result.stderr!r}"
    print("The checked driver verified protected writes and reported refusals without leaking the value")


if __name__ == "__main__":
    main()
