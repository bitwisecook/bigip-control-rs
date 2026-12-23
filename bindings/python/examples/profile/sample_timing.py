# SPDX-License-Identifier: MIT

from os import environ
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.profile import sample_timing

route, = sys.argv[1:]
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
    sample = sample_timing(driver, route, providers=providers)
except BigipError as error:
    sys.exit(f"{error.code}: {error.message}")
print(sample.device.member, sample.device.version, sample.device.build)
print(sample.timing.warning or "-")
for row in sample.timing.events:
    columns = (row.executions, row.min_cycles, row.aborts)
    print(row.event, *("-" if value is None else value for value in columns))
