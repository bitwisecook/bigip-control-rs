# SPDX-License-Identifier: MIT

import argparse
import os

from bigip_control import Adaptor, ArchiveDriver, Connection, Providers, RestDriver
from bigip_control.model import parse_monitor_policy
from bigip_control.model.objects import View

parser = argparse.ArgumentParser(description="Read a virtual server and follow its default pool.")
parser.add_argument("virtual", help="Qualified virtual server path")
parser.add_argument("--scf", help="Read an SCF snapshot instead of connecting to BIG-IP")
args = parser.parse_args()

if args.scf:
    driver = ArchiveDriver(Connection.file(args.scf))
    providers = None
else:
    host = os.environ["BIGIP_HOST"]
    driver = RestDriver(Connection.https(host, os.environ["BIGIP_USERNAME"], ca_file=os.environ.get("BIGIP_CA_FILE")))
    providers = Providers(credentials=lambda authority, account: os.environ["BIGIP_PASSWORD"])

device = Adaptor.open({"site": driver}, providers).device("site")
observations = device.load("ltm/virtual", args.virtual, follow=["default-pool"])
virtual = View.from_observations(observations).ltm.virtuals[args.virtual]
destination = virtual.destination
domain = "" if destination.route_domain is None else f"%{destination.route_domain}"
print(f"{destination.ip}{domain}", destination.port)

pool_link = virtual.links.default_pool
if pool_link.reason is None and pool_link.path is not None:
    pool = observations.get(device.key("ltm/pool", pool_link.path))
    monitor = pool.field("monitor").value if pool is not None else None
    if isinstance(monitor, str):
        print(pool_link.path, parse_monitor_policy(monitor).mode)
