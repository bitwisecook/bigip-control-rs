# SPDX-License-Identifier: MIT

"""Show the destination, the default pool and the iRules of a virtual server.

The program reads one object from a device. It changes nothing. Set BIGIP_HOST,
BIGIP_USERNAME and BIGIP_PASSWORD, then run:

    python virtual_configuration.py /Common/frontend
"""

import argparse
from os import environ

from bigip_control import Adaptor, Connection, Providers, TmshDriver
from bigip_control.model import ltm

parser = argparse.ArgumentParser(description="Read a BIG-IP virtual server's listener and links")
parser.add_argument("virtual", help="Qualified virtual server path")
parser.add_argument("--tmsh", action="store_true", help="Read through tmsh over the HTTPS connection")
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

# The connection reads through iControl REST. With --tmsh, the same connection runs tmsh commands.
# The steps after this one are the same for both.
driver = TmshDriver(Connection.shell_over_rest(connection)) if args.tmsh else connection
device = Adaptor.open({"site": driver}, providers).device("site")

view = device.load(ltm.Virtual, args.virtual)
virtual = view.get(ltm.Virtual, args.virtual)
if virtual is None:
    raise SystemExit(f"{args.virtual} is not present")

# Get the iRules before the first output. If the device gives a rule without its folder,
# this step raises an error, and the program shows no incomplete result.
rules = virtual.rules.names

# The destination is an IP address of Python with a port and a route domain.
listener = virtual.destination
if listener is None:
    raise SystemExit(f"{args.virtual} has no destination")
domain = listener.route_domain if listener.route_domain is not None else "-"
revision = virtual.observation.revision if virtual.observation else None
print(listener.ip, domain, listener.port, revision or "-")

# The program did not load the pool and the iRules. The state of a link gives the name.
print("pool", virtual.links.default_pool.name or "-")
for rule in rules:
    print("rule", rule)
