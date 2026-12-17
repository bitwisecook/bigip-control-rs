# SPDX-License-Identifier: MIT

import argparse
import os

from bigip_control import adaptor, transport

parser = argparse.ArgumentParser(description="Read a virtual server and follow its default pool.")
parser.add_argument("virtual", help="Qualified virtual server path")
parser.add_argument("--scf", help="Read an SCF snapshot instead of connecting to BIG-IP")
args = parser.parse_args()

driver = transport.SCF(args.scf) if args.scf else transport.IControlRest(
    host=os.environ["BIGIP_HOST"],
    username=os.environ["BIGIP_USERNAME"],
    password=os.environ["BIGIP_PASSWORD"],
)
appliance = adaptor.Adaptor(driver=driver)
virtual = appliance.virtual_server(args.virtual)
print(virtual.destination.address, virtual.destination.port)

pool = virtual.pool
if pool is not None:
    print(pool.path, pool.monitor_policy.mode)
