# SPDX-License-Identifier: MIT

import argparse
from os import environ

from bigip_control import Connection, Providers, RestDriver
from bigip_control.adaptor import Adaptor

parser = argparse.ArgumentParser(description="Read configured BIG-IP pool members")
parser.add_argument("pool", help="Qualified pool path")
parser.add_argument("--with-monitor", action="store_true", help="Read membership and monitor policy together")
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
pool = Adaptor(driver=driver, providers=providers).pool(args.pool)
configuration = pool.read_configuration() if args.with_monitor else None
members = configuration.members if configuration is not None else pool.members
for member in members:
    endpoint = member.endpoint
    if endpoint is None:
        print(member.name, "-")
    else:
        scope = endpoint.route_domain if endpoint.route_domain is not None else "-"
        port = endpoint.port if endpoint.port is not None else "-"
        print(member.name, endpoint.address, scope, port)
if configuration is not None:
    policy = configuration.monitor_policy
    label = f"{policy.mode}:{policy.minimum}" if policy.minimum is not None else policy.mode
    print("policy", label)
    print("revision", configuration.revision)
    for monitor in policy.monitors:
        print("monitor", monitor)
