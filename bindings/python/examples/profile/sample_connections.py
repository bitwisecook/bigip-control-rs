# SPDX-License-Identifier: MIT

"""Show the connections of the virtual servers on one port.

The program reads the connection table one time. It changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python sample_connections.py 443

For the same read with synthetic connections, run:

    python sample_connections.py --fixture
"""

from os import environ
import json
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.profile.connections import (
    Connection as ObservedConnection, ConnectionEndpoint, ConnectionSample, ConnectionTable, LegCounters,
    sample_connections,
)
from bigip_control.transport import Exchange, Response

class FixtureConnections(Exchange):
    def __init__(self):
        self.sample_reads = 0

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
            assert request.target == "/mgmt/tm/sys/connection?options=cs-server-port,443,all-properties"
            self.sample_reads += 1
            listener = {"csServerAddr": {"description": "192.0.2.10"}, "csServerPort": {"value": 443}}
            body = {"kind": "tm:sys:connection:connectionstats",
                    "selfLink": f"https://localhost{request.target}", "entries": {
                "selected": {"nestedStats": {"entries": {**listener,
                    "csClientAddr": {"description": "192.0.2.80%7"}, "csClientPort": {"value": 52001},
                    "csBytesIn": {"value": 2512}, "ssServerAddr": {"description": "198.51.100.10"},
                    "ssServerPort": {"value": 8443}, "ssBytesOut": {"value": 804}, "ssPacketsIn": {"value": 0},
                }}},
                "unselected": {"nestedStats": {"entries": {**listener,
                    "csClientAddr": {"description": "2001:db8::1"}, "csClientPort": {"value": 52002},
                }}},
            }}
            headers = (("X-F5-Api-Status", "Fixture returned a partial sample"),)
        return Response(200, headers, json.dumps(body).encode())


def run_fixture():
    exchange = FixtureConnections()
    driver = RestDriver(Connection.exchange(exchange))
    sample: ConnectionSample = sample_connections(driver, 443)
    table: ConnectionTable = sample.table
    selected, unselected = table.connections
    row: ObservedConnection = selected
    endpoint: ConnectionEndpoint = row.client
    assert row.origin is not None and unselected.origin is None
    assert endpoint.route_domain == 7 and str(endpoint.ip) == "192.0.2.80"
    print(f"Sample: {sample.device.member} port {table.listener_port}")
    print(f"Client: {endpoint.ip}%{endpoint.route_domain}; origin: {row.origin.ip}:{row.origin.port}")
    origin_leg: LegCounters = row.origin_leg
    assert origin_leg.packets_received == 0 and unselected.origin_leg.packets_received is None
    print(f"Origin leg: {origin_leg.bytes_sent} bytes sent, {origin_leg.packets_received} packets received")
    print("Second connection: no origin or origin counter")
    assert table.warning == "Fixture returned a partial sample"
    print(table.warning)
    assert exchange.sample_reads == 1


if sys.argv[1:] == ["--fixture"]:
    run_fixture()
    sys.exit(0)

listener_port, = sys.argv[1:]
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
    # Read the table one time. Connections that start or end during the read can be absent.
    sample = sample_connections(driver, int(listener_port), providers=providers)
except BigipError as error:
    sys.exit(f"{error.code}: {error.message}")
# Show the device that gave the sample. A warning tells if the sample is not complete.
print(sample.device.member, sample.device.version, sample.device.build)
if sample.table.warning is not None:
    print(sample.table.warning)
# Each connection has two legs: from the client to BIG-IP, and from BIG-IP to the origin server.
for row in sample.table.connections:
    print(row.client.ip, "-" if row.client.route_domain is None else row.client.route_domain,
          row.listener.ip, sample.table.listener_port)
    # A connection has no origin server before BIG-IP selects a pool member.
    if row.origin is not None:
        print(row.origin.ip, str(row.origin.port is not None).lower())
    # Show the bytes from the client, the bytes to the server and the packets from the server.
    # A sign "-" is a counter that the device did not give.
    counters = (row.client_leg.bytes_received, row.origin_leg.bytes_sent, row.origin_leg.packets_received)
    print(*(value if value is not None else "-" for value in counters))
