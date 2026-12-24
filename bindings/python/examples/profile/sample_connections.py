# SPDX-License-Identifier: MIT

"""Show the connections of the virtual servers on one port.

The program reads the connection table one time. It changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python sample_connections.py 443
"""

from os import environ
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.profile.connections import sample_connections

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
