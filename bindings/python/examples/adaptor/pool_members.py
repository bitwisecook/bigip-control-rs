# SPDX-License-Identifier: MIT

import argparse
import re
from ipaddress import ip_address
from os import environ

from bigip_control import Adaptor, Connection, Providers, RestDriver
from bigip_control.model import ltm, parse_monitor_policy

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
    ca_file=environ.get("BIGIP_CA_FILE"),
)
driver = RestDriver(connection)
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": driver}, providers).device("site")

# One load reads the pool with its members.
key = device.key("ltm/pool", args.pool)
observation = device.load(keys=[key]).get(key)
if observation is None or observation.presence != "present":
    raise SystemExit(f"{args.pool} is not present")
if observation.field("members").state != "known":
    raise SystemExit(f"the member list of {args.pool} is not known")

pool = ltm.Pool(observation)
for name, member in sorted(pool.members.items()):
    # The node has the address in its name if the device does not give the address.
    text, _, route_domain = str(member.address or member.node.rpartition("/")[2]).partition("%")
    try:
        address = ip_address(text)
    except ValueError:
        print(name, "-")
        continue
    print(name, address, route_domain or "-", re.split(r"[:.]", name)[-1])
if args.with_monitor:
    policy = parse_monitor_policy(pool.monitor or "default")
    print("policy", policy.mode if policy.minimum is None else f"{policy.mode}:{policy.minimum}")
    print("revision", observation.revision)
    for monitor in policy.monitors:
        print("monitor", monitor)
