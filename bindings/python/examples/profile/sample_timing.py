# SPDX-License-Identifier: MIT

"""Show how long the events of an iRule take on a device.

The iRule must have timing on. The program changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python sample_timing.py /Common/redirect
"""

from os import environ
import sys

from bigip_control import BigipError, Connection, Providers, RestDriver
from bigip_control.profile import sample_timing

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
