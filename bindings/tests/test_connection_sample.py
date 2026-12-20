# SPDX-License-Identifier: MIT

"""A connection sample has correct addresses on the two legs and loses no digits of a 64-bit counter."""

from ipaddress import ip_address
import json
from http import HTTPStatus
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import test_timing_sample as fixture

PORT = 19960
STATS = "/mgmt/tm/sys/connection"
DATA = Path(__file__).resolve().parents[2] / "fixtures/rest-stats.jsonl"
EXPECTED = (
    "machineId:sdk-fixture 21.1.0 0.0.26\n"
    "FIXTURE_WARNING\n2001:db8::80 0 192.0.2.24 19960\n192.0.2.80 true\n"
    "18446744073709551615 0 -\n"
)


def response(mode):
    for line in DATA.read_text(encoding="utf-8").splitlines():
        body = json.loads(line)
        if body.get("kind") == "tm:sys:connection:connectionstats":
            row, = body["entries"].values()
            fields = row["nestedStats"]["entries"]
            fields["csClientAddr"]["description"] = "2001:db8::80%0"
            fields["csBytesIn"]["value"] = (1 << 64) - 1
            fields["ssBytesOut"]["value"] = 0
            del fields["ssPacketsIn"]
            if mode == "client_only":
                for key in ("ssClientAddr", "ssClientPort", "ssServerAddr", "ssServerPort", "ssBytesOut"):
                    del fields[key]
            return body
    raise AssertionError("connection stats fixture missing")


class ConnectionHandler(fixture.TimingHandler):
    argument = str(PORT)
    stats_path = f"{STATS}?options=cs-server-port,{PORT},all-properties"
    expected_output = EXPECTED
    extra_modes = ("client_only",)

    @classmethod
    def matches_output(cls, output, mode):
        lines = output.splitlines(keepends=True)
        if len(lines) < 3 or not (fields := lines[2].split(" ", 1))[0]:
            return False
        try:
            address = ip_address(fields[0]).compressed
        except ValueError:
            return False
        lines[2] = " ".join([address, *fields[1:]])
        expected = cls.expected_output
        if mode == "client_only":
            expected = expected.replace("192.0.2.80 true\n", "").replace("18446744073709551615 0 -", "18446744073709551615 - -")
        return "".join(lines) == expected

    def do_GET(self):
        target = urlsplit(self.path)
        if target.path != STATS:
            super().do_GET()
            return
        self.requests.append(self.path)
        if self.headers.get("Authorization") != fixture.AUTHORIZATION:
            self.send(HTTPStatus.UNAUTHORIZED)
        elif parse_qs(target.query) != {"options": [f"cs-server-port,{PORT},all-properties"]}:
            self.send(HTTPStatus.BAD_REQUEST, {"message": "unexpected connection filter"})
        elif self.mode == "denied":
            self.send(HTTPStatus.UNAUTHORIZED, {
                "code": 401, "message": "user doesn't have access to show sys connection", "apiError": 1,
            })
        else:
            self.send(HTTPStatus.OK, response(self.mode), (("X-F5-Api-Status", "FIXTURE_WARNING"),))


if __name__ == "__main__":
    fixture.main(ConnectionHandler)
