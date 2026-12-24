# SPDX-License-Identifier: MIT

"""Show the address and the port of each member of a pool.

The program reads one pool from a device. It changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python pool_members.py /Common/backend
"""

import argparse
import re
from os import environ

from bigip_control import Adaptor, Connection, Providers
from bigip_control.model import addresses, ltm

parser = argparse.ArgumentParser(description="Read configured BIG-IP pool members")
parser.add_argument("pool", help="Qualified pool path")
parser.add_argument("--with-monitor", action="store_true", help="Read membership and monitor policy together")
args = parser.parse_args()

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

# The library asks for the password only when it logs in, and does not keep it.
providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": connection}, providers).device("site")

# One load reads the pool with its members, thus all the data has one revision.
view = device.load(ltm.Pool, args.pool)
pool = view.get(ltm.Pool, args.pool)
if pool is None:
    raise SystemExit(f"{args.pool} is not present")

# The driver can be unable to prove that the list is complete. Do not show such a list.
if pool.field_state("members").state != "known":
    raise SystemExit(f"the member list of {args.pool} is not known")

for name, member in sorted(pool.members.items()):
    address = member.address
    if address is None:
        # The device did not give the address. The name of the node is frequently the address.
        node = (member.links.node.name or "").rpartition("/")[2]
        try:
            address = addresses.parse_address(node)
        except ValueError:
            # The node has a host name, and its address is not known here.
            print(name, "-")
            continue
    route_domain = "-" if address.route_domain is None else address.route_domain
    print(name, address.ip, route_domain, re.split(r"[:.]", name)[-1])

if args.with_monitor:
    # The rule tells how many monitors must succeed before a member gets traffic.
    rule = pool.monitor
    mode = rule.mode if rule else "default"
    print("policy", mode if rule is None or rule.minimum is None else f"{mode}:{rule.minimum}")
    print("revision", pool.observation.revision if pool.observation else None)
    # The program did not load the monitors. The names are in the rule.
    for monitor in rule.monitors.names if rule else ():
        print("monitor", monitor)
