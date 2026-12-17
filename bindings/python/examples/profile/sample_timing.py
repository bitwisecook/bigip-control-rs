# SPDX-License-Identifier: MIT

from os import environ
import sys

from bigip_control.adaptor import Adaptor
from bigip_control.transport import IControlRest

route, = sys.argv[1:]
host = environ["BIGIP_HOST"]
driver = IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
sample = Adaptor(driver=driver).rule(route).sample_timing()
print(sample.device.member, sample.device.version, sample.device.build)
print(sample.timing.warning or "-")
for row in sample.timing.events:
    columns = (row.executions, row.min_cycles, row.aborts)
    print(row.event, *("-" if value is None else value for value in columns))
