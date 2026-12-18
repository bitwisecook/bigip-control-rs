# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Only the driver of a language gets the value of a secret, and the device must encrypt it."""

from functools import partial
from http import HTTPStatus
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from test_rest_fixture import AUTHORIZATION, IDENTITY, Handler, serve_https

VALUE = 'sentinel "hunter2" \\ é'
PATH = "/mgmt/tm/ltm/monitor/http/~Common~probe"
ABSENT = {"code": 404, "apiError": 3, "message": "01020036:3: The requested Monitor (/Common/probe) was not found."}
SUCCESS = "password of ltm monitor http /Common/probe: encrypted\n"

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


class MonitorHandler(Handler):
    """Has one monitor. The mode selects what the device does with the change."""

    def __init__(self, mode, requests, *args):
        self.mode = mode
        super().__init__(requests, *args)

    def do_GET(self):
        if self.headers.get("Authorization") != AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
        elif self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
        elif self.path != PATH or self.mode == "absent":
            self.send(HTTPStatus.NOT_FOUND, ABSENT)
        else:
            monitor = {"kind": "tm:ltm:monitor:http:httpstate", "name": "probe", "fullPath": "/Common/probe"}
            if self.requests:
                monitor["password"] = VALUE if self.mode == "clear" else "$M$ab$sealed"
            self.send(HTTPStatus.OK, monitor)

    def do_PATCH(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.requests.append((self.path, body))
        if self.mode == "refused":
            self.send(HTTPStatus.BAD_REQUEST, {"code": 400, "message": f"{body['password']} is not valid"})
        else:
            self.send(HTTPStatus.OK, {"name": "probe", "password": "$M$ab$sealed"})


def run(command, mode, *, variable=None, file=None, secret="checkout-probe"):
    """Return the result of the program and the changes that the device got."""
    requests = []
    with tempfile.TemporaryDirectory() as folder, serve_https(partial(MonitorHandler, mode, requests)) as port:
        if file is not None:
            Path(folder, secret).write_text(file, encoding="utf-8")
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1", SECRETS_DIRECTORY=folder)
        env.pop("SHOP_CHECKOUT_PROBE", None)
        if variable is not None:
            env["SHOP_CHECKOUT_PROBE"] = variable
        result = subprocess.run([*command, "ltm monitor http", "/Common/probe", "password", secret],
                                env=env, capture_output=True, encoding="utf-8", timeout=120, check=False)
    for text in (result.stdout, result.stderr):
        assert "sentinel" not in text and "hunter2" not in text, f"{mode}: the program printed a secret"
    return result, requests


def main():
    command = sys.argv[sys.argv.index("--") + 1:]
    change = [(PATH, {"password": VALUE})]
    for places in ({"variable": VALUE}, {"file": VALUE}, {"variable": VALUE, "file": "sentinel other"}):
        result, requests = run(command, "encrypts", **places)
        assert (result.returncode, result.stdout) == (0, SUCCESS), f"{places}: {result.stdout!r} {result.stderr!r}"
        assert requests == change, f"{places}: the device got {requests}"
    for mode, places, reason, sent in (
        ("encrypts", {}, "not_found", []),
        ("encrypts", {"variable": "", "file": VALUE}, "invalid_value", []),
        ("encrypts", {"variable": f"$M$ab${VALUE}"}, "invalid_value", []),
        ("absent", {"variable": VALUE}, "not_written", []),
        ("refused", {"variable": VALUE}, "refused", change),
        ("clear", {"variable": VALUE}, "not_encrypted", change),
    ):
        result, requests = run(command, mode, **places)
        assert result.returncode != 0 and not result.stdout, f"{reason}: {result.stdout!r}"
        assert reported(result.stderr).startswith(f"{reason}: "), f"{reason}: {result.stderr!r}"
        assert requests == sent, f"{reason}: the device got {requests}"
    print("Only the driver sent the secret, and the program printed no part of it")


if __name__ == "__main__":
    main()
