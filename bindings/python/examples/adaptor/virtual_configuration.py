# SPDX-License-Identifier: MIT

import argparse
from os import environ

from bigip_control.adaptor import Adaptor
from bigip_control.transport import IControlRest, TMSH

parser = argparse.ArgumentParser(description="Read a BIG-IP virtual server's listener and links")
parser.add_argument("virtual", help="Qualified virtual server path")
parser.add_argument("--tmsh", action="store_true", help="Read through tmsh over the HTTPS connection")
args = parser.parse_args()
host = environ["BIGIP_HOST"]
connection = IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
driver = TMSH(connection) if args.tmsh else connection
readback = Adaptor(driver=driver).virtual_server(args.virtual).read_configuration()
endpoint = readback.destination
domain = endpoint.route_domain if endpoint.route_domain is not None else "-"
port = endpoint.port if endpoint.port is not None else "-"
print(endpoint.address, domain, port, readback.revision)
print("pool", readback.pool.path if readback.pool is not None else "-")
for rule in readback.rules:
    print("rule", rule.path)
