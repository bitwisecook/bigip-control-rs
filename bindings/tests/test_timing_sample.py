# SPDX-License-Identifier: MIT

"""A timing sample fails if the device changes during the read or denies it."""

import argparse
from functools import partial
from http import HTTPStatus
import json
import os
from pathlib import Path
import subprocess

from test_rest_fixture import IDENTITY, TokenHandler, serve_https

DEVICES = "/mgmt/tm/cm/device"
IDENTIFY = ["/mgmt/tm/sys/version", DEVICES]
DOCUMENT = Path(__file__).resolve().parents[2] / "fixtures/profiler/rule-timing.json"


class TimingHandler(TokenHandler):
    argument = "/Common/checkout"
    stats_path = "/mgmt/tm/ltm/rule/~Common~checkout/stats"
    expected_output = "machineId:sdk-fixture 21.1.0 0.0.26\nFIXTURE_WARNING\nHTTP_REQUEST 9007199254740993 0 -\n"

    extra_modes = ()

    @classmethod
    def matches_output(cls, output, mode):
        return output == cls.expected_output

    def __init__(self, mode, requests, *args):
        self.mode = mode
        super().__init__(requests, *args)

    def do_GET(self):
        self.requests.append(self.path)
        if not self.authenticated():
            self.send(HTTPStatus.UNAUTHORIZED)
        elif self.path == DEVICES and self.mode == "peer_change" and self.stats_path in self.requests:
            self.send(HTTPStatus.OK, {"items": [{"selfDevice": True, "machineId": "other-peer"}]})
        elif self.path in IDENTITY:
            self.send(HTTPStatus.OK, IDENTITY[self.path])
        elif self.path == self.stats_path:
            if self.mode == "denied":
                denied = self.permission_denial()
                self.send(denied, {
                    "code": denied, "message": "user doesn't have access to show ltm rule", "apiError": 1,
                })
            else:
                body = json.loads(DOCUMENT.read_text(encoding="utf-8"))
                body["selfLink"] = f"https://localhost{self.stats_path}?ver=21.1.0"
                self.send(HTTPStatus.OK, body, (("X-F5-Api-Status", "FIXTURE_WARNING"),))
        else:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected timing fixture GET"})


def verify(handler, command, mode, expected_error=None, expected_code=None):
    requests = []
    with serve_https(partial(handler, mode, requests)) as port:
        env = dict(
            os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
            BIGIP_REST_PORT=str(port), BIGIP_REST_TEST_INSECURE="1",
        )
        result = subprocess.run([*command, handler.argument], env=env, capture_output=True, text=True, timeout=60, check=False)
    expected_requests = [*IDENTIFY, *IDENTIFY, handler.stats_path]
    if mode != "denied":
        expected_requests.extend(IDENTIFY)
    if requests != expected_requests:
        raise SystemExit(f"{mode}: unexpected requests {requests}, client stderr {result.stderr!r}")
    if expected_error is None:
        success = result.returncode == 0 and handler.matches_output(result.stdout, mode)
    else:
        success = result.returncode != 0 and expected_error in result.stderr and not result.stdout
        if expected_code is not None:
            success = success and result.stderr.startswith(f"{expected_code}: ")
    if not success:
        raise SystemExit(f"{mode}: unexpected timing result {result.stdout!r} {result.stderr!r}")


def main(handler=TimingHandler):
    parser = argparse.ArgumentParser(description="Check read-only sampling through loopback HTTPS.")
    codes = parser.add_mutually_exclusive_group()
    codes.add_argument("--check-codes", action="store_true", help="check the codes of direct timing clients")
    codes.add_argument("--taxonomy-codes", action="store_true", help="check the namespaced codes of bridge clients")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the sampling example command")
    verify(handler, command, "read")
    for mode in handler.extra_modes:
        verify(handler, command, mode)
    def code(direct, taxonomy):
        if args.taxonomy_codes:
            return taxonomy
        return direct if args.check_codes else None

    verify(handler, command, "peer_change", "belongs to another device or build", code("wrong_device", "bigip.device.identity-changed"))
    verify(handler, command, "denied", "doesn't have access", code("denied", "bigip.protocol.denied"))


if __name__ == "__main__":
    main()
