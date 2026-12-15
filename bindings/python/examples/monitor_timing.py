# SPDX-License-Identifier: MIT

import argparse
from os import environ

from f5orchestrator.adaptor import Adaptor
from f5orchestrator.drivers import IControlRest

parser = argparse.ArgumentParser(description="Read a BIG-IP TCP monitor's probe timing")
parser.add_argument("monitor", help="Qualified TCP monitor path")
args = parser.parse_args()
host = environ["BIGIP_HOST"]
driver = IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
timing = Adaptor(driver=driver).monitor(args.monitor).read_timing()
print(timing.interval, timing.timeout, timing.revision)
