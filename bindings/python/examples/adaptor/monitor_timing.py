# SPDX-License-Identifier: MIT

import argparse
from os import environ

from bigip_control import Connection, Providers, RestDriver
from bigip_control.adaptor import Adaptor

parser = argparse.ArgumentParser(description="Read a BIG-IP TCP monitor's probe timing")
parser.add_argument("monitor", help="Qualified TCP monitor path")
args = parser.parse_args()
host = environ["BIGIP_HOST"]
port = int(environ.get("BIGIP_REST_PORT", "443"))
authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
connection = Connection.https(
    authority, environ["BIGIP_USERNAME"],
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
driver = RestDriver(connection)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
timing = Adaptor(driver=driver, providers=providers).monitor(args.monitor).read_timing()
print(timing.interval, timing.timeout, timing.revision)
