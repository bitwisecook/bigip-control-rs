# SPDX-License-Identifier: MIT

"""Read a virtual server with its pool, its monitors and its iRules from an archive.

The program does not connect to a device, and it changes nothing. The archive must have
the objects of the example in one folder. The default folder is /Tenant/App.

    python archive.py scf|ucs|qkview PATH [FOLDER]
"""

import argparse

from bigip_control import Adaptor, ArchiveDriver, Connection
from bigip_control.model import gtm, ltm

parser = argparse.ArgumentParser(description="Read a virtual server and its links from an archive")
parser.add_argument("format", choices=["scf", "ucs", "qkview"])
parser.add_argument("path", help="Path of the archive")
parser.add_argument("folder", nargs="?", default="/Tenant/App", help="Folder of the objects")
args = parser.parse_args()
folder = args.folder

# Open the archive as a device. The steps after this one are the same for a live device.
driver = ArchiveDriver(Connection.file(args.path), format=args.format)
device = Adaptor.open({"archive": driver}).device("archive")

# Load the virtual servers. Follow the links to the pools, the monitors and the iRules.
# The steps after this one use the view, and do not read the archive.
view = device.load(ltm.Virtual, follow=["default_pool.monitor", "rules"])
servers = view.all(ltm.Virtual)

# The destination is an IP address of Python with a port and a route domain.
virtual = servers[f"{folder}/checkout"]
print(virtual.destination)

# Follow the link to the default pool. The property is None if the server has no pool.
pool = virtual.default_pool
if pool is None:
    raise SystemExit(f"{virtual.name} has no default pool")
print(pool.name)

# Show each iRule and its code, in the order in which BIG-IP runs them.
for rule in virtual.rules:
    print(rule.name)
    print(rule.definition)

# Show the node of each member. The program did not load the nodes, so it uses only their names.
for name, member in pool.members.items():
    print(name, member.links.node.name)

# The monitor rule tells how many monitors must succeed. It also has a link to each monitor.
print(pool.monitor.mode if pool.monitor else "default")
for monitor in pool.monitor.monitors if pool.monitor else ():
    # A monitor can have one of many kinds. This example shows only the timing of TCP monitors.
    if isinstance(monitor, ltm.MonitorTcp):
        print("tcp", monitor.interval, monitor.timeout)

# Load the DNS objects of the archive. A wide IP has pools, and a DNS pool has members.
view = device.load([gtm.WideipA, gtm.PoolA])
wide_ip = view.all(gtm.WideipA)[f"{folder}/checkout.example.test"]
print(wide_ip.ref.kind, wide_ip.pool_lb_mode, *wide_ip.pools)
for dns_pool in view.all(gtm.PoolA).values():
    print(dns_pool.ref.kind, dns_pool.load_balancing_mode, *dns_pool.members)

# A QKView can leave data out. The rules property then raises an error, and is not empty.
# The state of the field tells the difference between no iRules and iRules that are not known.
omitted = servers[f"{folder}/without-rules"].field_state("rules")
print("no rules" if omitted.state == "unset" else f"rules are {omitted.state}")
