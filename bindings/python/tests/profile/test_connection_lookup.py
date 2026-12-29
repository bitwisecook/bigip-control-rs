# SPDX-License-Identifier: MIT

"""Native endpoint filters on the two legs of the REST connection table."""

from datetime import timezone
from ipaddress import ip_address
import json
from pathlib import Path
import unittest
from urllib.parse import parse_qs, urlsplit

from bigip_control import BigipError, Connection, RestDriver
from bigip_control.profile.connections import ConnectionEnd, EndpointMatch, lookup_connections
from bigip_control.transport import Exchange, Response


CAPTURE = Path(__file__).resolve().parents[4] / "fixtures/rest-stats.jsonl"
TARGET = "/mgmt/tm/sys/connection"
EXPECTED = "cs-client-addr,192.0.2.80%7,cs-client-port,36194,ss-server-port,19990,all-properties"


class ConnectionFixture(Exchange):
    def __init__(self, *, other_origin=False):
        self.requests = []
        self.other_origin = other_origin

    def send(self, request):
        self.requests.append(request.target)
        if request.method != "GET":
            raise AssertionError(f"Unexpected method {request.method}")
        target = urlsplit(request.target)
        if target.path == "/mgmt/tm/sys/version":
            body = {"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"},
                "Build": {"description": "0.0.3"},
            }}}}}
        elif target.path == "/mgmt/tm/cm/device":
            body = {"items": [{"selfDevice": True, "machineId": "fixture"}]}
        elif target.path == TARGET and parse_qs(target.query) == {"options": [EXPECTED]}:
            records = (json.loads(line) for line in CAPTURE.read_text().splitlines())
            body = next(row for row in records if row["kind"] == "tm:sys:connection:connectionstats")
            body["selfLink"] = "https://localhost" + request.target + "&ver=21.1.0.4"
            fields = next(iter(body["entries"].values()))["nestedStats"]["entries"]
            fields["csClientAddr"]["description"] = "192.0.2.80%7"
            if self.other_origin:
                fields["ssServerPort"]["value"] = 19991
        else:
            raise AssertionError(f"Unexpected target {request.target}")
        return Response(200, (), json.dumps(body).encode())


class ConnectionLookupTests(unittest.TestCase):
    def test_native_lookup_validates_and_attributes_both_legs(self):
        client = EndpointMatch(ip_address("192.0.2.80"), 7, 36194)
        origin = EndpointMatch(port=19990)
        endpoints = {ConnectionEnd.CLIENT: client, ConnectionEnd.ORIGIN: origin}
        fixture = ConnectionFixture()
        driver = RestDriver(Connection.exchange(fixture))
        sample = lookup_connections(driver, endpoints, max_rows=10)
        self.assertEqual(sample.device.member, "machineId:fixture")
        self.assertEqual(sample.read_started_at.tzinfo, timezone.utc)
        self.assertEqual(dict(sample.endpoints), endpoints)
        self.assertEqual(sample.max_rows, 10)
        row, = sample.connections
        self.assertEqual(row.client.route_domain, 7)
        self.assertEqual(row.origin.port, 19990)
        self.assertEqual(sum(target.startswith(TARGET) for target in fixture.requests), 1)

        other = ConnectionFixture(other_origin=True)
        driver = RestDriver(Connection.exchange(other))
        with self.assertRaises(BigipError) as raised:
            lookup_connections(driver, endpoints, max_rows=10)
        self.assertEqual(raised.exception.code, "bigip.rest.reply")
        self.assertEqual(sum(target.startswith(TARGET) for target in other.requests), 1)

    def test_missing_selector_fails_before_the_driver_reads(self):
        fixture = ConnectionFixture()
        driver = RestDriver(Connection.exchange(fixture))
        with self.assertRaises(BigipError):
            lookup_connections(driver, {}, max_rows=10)
        self.assertEqual(fixture.requests, [])
