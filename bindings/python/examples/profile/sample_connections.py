# SPDX-License-Identifier: MIT

from os import environ
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.profile.connections import sample_connections

listener_port, = sys.argv[1:]
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
    ca_file=environ.get("BIGIP_CA_FILE"),
)
driver = RestDriver(connection)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
try:
    sample = sample_connections(driver, int(listener_port), providers=providers)
except BigipError as error:
    sys.exit(f"{error.code}: {error.message}")
print(sample.device.member, sample.device.version, sample.device.build)
if sample.table.warning is not None:
    print(sample.table.warning)
for row in sample.table.connections:
    print(row.client.ip, "-" if row.client.route_domain is None else row.client.route_domain,
          row.listener.ip, sample.table.listener_port)
    if row.origin is not None:
        print(row.origin.ip, str(row.origin.port is not None).lower())
    counters = (row.client_leg.bytes_received, row.origin_leg.bytes_sent, row.origin_leg.packets_received)
    print(*(value if value is not None else "-" for value in counters))
