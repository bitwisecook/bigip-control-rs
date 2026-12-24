# SPDX-License-Identifier: MIT

"""Follow a virtual server to its default pool.

The program reads a device, or an SCF file with --scf. It changes nothing. For a device,
set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.

    python observe.py /Common/checkout --scf checkout.scf
"""

import argparse
import os

from bigip_control import Adaptor, Connection, Providers
from bigip_control.model import ltm

parser = argparse.ArgumentParser(description="Read a virtual server and follow its default pool.")
parser.add_argument("virtual", help="Qualified virtual server path")
parser.add_argument("--scf", help="Read an SCF snapshot instead of connecting to BIG-IP")
args = parser.parse_args()

# The library selects the driver for the connection: the archive driver for a file, and
# iControl REST for HTTPS. The steps after this one are the same for both.
if args.scf:
    connection = Connection.file(args.scf)
    providers = None
else:
    host = os.environ["BIGIP_HOST"]
    connection = Connection.https(host, os.environ["BIGIP_USERNAME"], ca_file=os.environ.get("BIGIP_CA_FILE"))
    providers = Providers(credentials=lambda authority, account: os.environ["BIGIP_PASSWORD"])
device = Adaptor.open({"site": connection}, providers).device("site")

# One load reads the virtual server and its default pool. The view does not change after that.
view = device.load(ltm.Virtual, args.virtual, follow=["default_pool"])
virtual = view.get(ltm.Virtual, args.virtual)
if virtual is None or virtual.destination is None:
    raise SystemExit(f"{args.virtual} is not present, or has no destination")

# The destination is an IP address of Python with a port and a route domain.
destination = virtual.destination
domain = "" if destination.route_domain is None else f"%{destination.route_domain}"
print(f"{destination.ip}{domain}", destination.port)

# Follow the link. This step does not read from the device.
pool = virtual.default_pool
if pool is not None and pool.monitor is not None:
    print(pool.name, pool.monitor.mode)
