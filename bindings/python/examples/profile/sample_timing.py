# SPDX-License-Identifier: MIT

"""Show how long the events of an iRule take on a device.

The iRule must have timing on. The program changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python sample_timing.py /Common/redirect

To compare saved timing with a synthetic connected sample, run:

    python sample_timing.py --fixture
"""

from os import environ
import json
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.profile import DeviceIdentity, EventTiming, RuleTiming, TimingSample, parse_timing, sample_timing
from bigip_control.transport import Exchange, Response

RULE = "/Common/checkout"
TIMING_PATH = "/mgmt/tm/ltm/rule/~Common~checkout/stats"


def timing_response():
    kind = "tm:ltm:rule:rulestats"
    fields = {"tmName": {"description": RULE}, "eventType": {"description": "HTTP_REQUEST"},
              "priority": {"value": 500}, "totalExecutions": {"value": 9_007_199_254_740_993},
              "aborts": {"value": 0}, "minCycles": {"value": 31}}
    return {"kind": kind, "selfLink": f"https://localhost{TIMING_PATH}", "generation": 3,
            "entries": {"handler": {"nestedStats": {"kind": kind, "entries": fields}}}}


class FixtureTiming(Exchange):
    def __init__(self):
        self.timing_reads = 0

    def send(self, request):
        assert request.method == "GET"
        headers = ()
        if request.target == "/mgmt/tm/sys/version":
            body = {"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
            }}}}}
        elif request.target == "/mgmt/tm/cm/device":
            body = {"items": [{"selfDevice": True, "machineId": "fixture"}]}
        else:
            assert request.target == TIMING_PATH
            self.timing_reads += 1
            body = timing_response()
            headers = (("X-F5-Api-Status", "Fixture timing warning"),)
        return Response(200, headers, json.dumps(body).encode())


def run_fixture():
    saved: RuleTiming = parse_timing(RULE, json.dumps(timing_response()))
    event: EventTiming = saved.events[0]
    assert event.executions == 9_007_199_254_740_993 and event.aborts == 0 and event.failures is None
    assert event.min_cycles == 31
    print(f"Saved: {event.event} priority {event.priority}, {event.executions} executions")
    print(f"Counters: {event.min_cycles} minimum cycles, {event.aborts} aborts, failures unavailable")

    exchange = FixtureTiming()
    driver = RestDriver(Connection.exchange(exchange))
    sample: TimingSample = sample_timing(driver, RULE)
    device: DeviceIdentity = sample.device
    assert sample.timing.events == saved.events
    assert sample.timing.generation == saved.generation == 3
    assert sample.timing.warning == "Fixture timing warning"
    assert exchange.timing_reads == 1
    print(f"Sample: {device.member}, generation {sample.timing.generation}, {sample.timing.warning}")


if sys.argv[1:] == ["--fixture"]:
    run_fixture()
    sys.exit(0)

route, = sys.argv[1:]
# Connect through HTTPS to iControl REST. The environment has the address and the account.
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
# Always verify the certificate of a real device. Only the local test server has none.
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    ca_file=environ.get("BIGIP_CA_FILE"),
)
driver = RestDriver(connection)
# The library asks for the password only when it logs in, and does not keep it.
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
try:
    # Read the statistics of the iRule one time.
    sample = sample_timing(driver, route, providers=providers)
except BigipError as error:
    sys.exit(f"{error.code}: {error.message}")
# Show the device that gave the sample, and a warning if the numbers are not reliable.
print(sample.device.member, sample.device.version, sample.device.build)
print(sample.timing.warning or "-")
# Show each event: how many times it ran, its shortest time in CPU cycles, and its aborts.
# A sign "-" is a number that the device did not give.
for row in sample.timing.events:
    columns = (row.executions, row.min_cycles, row.aborts)
    print(row.event, *("-" if value is None else value for value in columns))
