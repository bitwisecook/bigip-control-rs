# SPDX-License-Identifier: MIT

"""Monitor timing is exact. An incomplete or incorrect response causes an error."""

import argparse
from functools import partial
from http import HTTPStatus
import os
import subprocess

from test_rest_fixture import IDENTITY, TokenHandler, only, serve_https

MONITOR = "/Tenant/Apps/probe"
TARGET = "/mgmt/tm/ltm/monitor/tcp/~Tenant~Apps~probe?expandSubcollections=true"
COMPLETE = {"kind": "tm:ltm:monitor:tcp:tcpstate", "fullPath": MONITOR, "generation": 9, "interval": 5, "timeout": 16}


class MonitorHandler(TokenHandler):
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
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected monitor request"})


def verify(command, response, expected):
    requests = []
    with serve_https(partial(MonitorHandler, response, requests)) as port:
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1")
        result = subprocess.run([*command, MONITOR], env=env, encoding="utf-8", capture_output=True, timeout=60, check=False)
    success = (result.returncode != 0 and not result.stdout) if expected is None else (
        result.returncode == 0 and result.stdout == expected
    )
    if not only(requests, TARGET) or not success:
        raise SystemExit(f"monitor fixture returned {result.stdout!r} {result.stderr!r} for {requests!r}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full-width", action="store_true", help="require an exact signed 64-bit result")
    parser.add_argument("--safe-integers", action="store_true",
                        help="require an error for an integer that a JavaScript number does not hold")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        parser.error("supply the monitor client command")
    verify(command, COMPLETE, "5 16 9\n")
    verify(command, dict(COMPLETE, interval=0), "0 16 9\n")
    verify(command, {key: value for key, value in COMPLETE.items() if key != "timeout"}, None)
    # REST gives some numbers as text.
    verify(command, dict(COMPLETE, timeout="16"), "5 16 9\n")
    verify(command, dict(COMPLETE, timeout="sixteen"), None)
    verify(command, dict(COMPLETE, fullPath="/Tenant/Apps/other"), None)
    # The catalogue gives these fields as integers, which hold 64 bits with a sign.
    verify(command, dict(COMPLETE, interval=1 << 63), None)
    wide = (1 << 63) - 1 if args.full_width else 9_007_199_254_740_993
    verify(command, dict(COMPLETE, interval=wide), None if args.safe_integers else f"{wide} 16 9\n")
    if args.safe_integers:
        verify(command, dict(COMPLETE, interval=(1 << 53) - 1), f"{(1 << 53) - 1} 16 9\n")
