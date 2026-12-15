# SPDX-License-Identifier: MIT

from os import environ
import sys

from f5orchestrator.adaptor import Adaptor
from f5orchestrator.drivers import IControlRest

listener_port, = sys.argv[1:]
host = environ["BIGIP_HOST"]
driver = IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
sample = Adaptor(driver=driver).sample_connections(int(listener_port))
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
