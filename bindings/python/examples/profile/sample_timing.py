# SPDX-License-Identifier: MIT

from os import environ
import sys

from bigip_control import Connection, Providers, RestDriver
from bigip_control.adaptor import Adaptor

route, = sys.argv[1:]
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
driver = RestDriver(connection)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
sample = Adaptor(driver=driver, providers=providers).rule(route).sample_timing()
print(sample.device.member, sample.device.version, sample.device.build)
print(sample.timing.warning or "-")
for row in sample.timing.events:
    columns = (row.executions, row.min_cycles, row.aborts)
    print(row.event, *("-" if value is None else value for value in columns))
