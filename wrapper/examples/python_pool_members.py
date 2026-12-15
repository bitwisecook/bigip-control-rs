# SPDX-License-Identifier: MIT

import argparse
from os import environ

from f5orchestrator.adaptor import Adaptor
from f5orchestrator.drivers import IControlRest

parser = argparse.ArgumentParser(description="Read configured BIG-IP pool members")
parser.add_argument("pool", help="Qualified pool path")
parser.add_argument("--with-monitor", action="store_true", help="Read membership and monitor policy together")
args = parser.parse_args()
host = environ["BIGIP_HOST"]
driver = IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
pool = Adaptor(driver=driver).pool(args.pool)
configuration = pool.read_configuration() if args.with_monitor else None
members = configuration.members if configuration is not None else pool.named_members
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
