# SPDX-License-Identifier: MIT

"""Read a virtual server with its pool, monitors and iRules from an archive."""

import sys

from bigip_control import Adaptor, ArchiveDriver, Connection
from bigip_control.model import gtm, ltm, parse_monitor_policy

if len(sys.argv) not in (3, 4):
    sys.exit("usage: archive.py scf|ucs|qkview PATH [FOLDER]")
format_name, path = sys.argv[1:3]
folder = sys.argv[3] if len(sys.argv) > 3 else "/Tenant/App"
driver = ArchiveDriver(Connection.file(path), format=format_name)
device = Adaptor.open({"archive": driver}).device("archive")
view = device.load("ltm/virtual", follow=["default-pool.monitor", "rules"])

virtual = ltm.Virtual(view.get(device.key("ltm/virtual", f"{folder}/checkout")))
print(virtual.destination)
if virtual.default_pool is None:
    sys.exit(f"{virtual.key.name} has no default pool")

pool = ltm.Pool(view.get(device.key("ltm/pool", virtual.default_pool)))
print(pool.key.name)
for name in virtual.rules or ():
    print(name)
    print(view.get(device.key("ltm/rule", name)).field("code").value)
for name, member in pool.members.items():
    print(name, member.node)
policy = parse_monitor_policy(pool.monitor or "default")
print(policy.mode)
# A monitor name does not tell its kind.
for key in view.keys():
    if key.kind.startswith("ltm/monitor/") and key.name in policy.monitors:
        monitor = view.get(key)
        print(key.kind.rpartition("/")[2], monitor.field("interval").value, monitor.field("timeout").value)

key = device.key("gtm/wideip/a", f"{folder}/checkout.example.test")
wide_ip = gtm.WideipA(device.load(keys=[key]).get(key))
print(key.kind, wide_ip.pool_lb_mode, *(part.key.name for part in wide_ip.observation.parts.values()))
for dns_pool in gtm.PoolA.all_in(device.load("gtm/pool/a")).values():
    members = (part.key.name for part in dns_pool.observation.parts.values())
    print(dns_pool.key.kind, dns_pool.load_balancing_mode, *members)

# A QKView can leave data out. Then the field is unread, and ltm.Virtual.rules raises NotLoadedError.
omitted = view.get(device.key("ltm/virtual", f"{folder}/without-rules")).field("rules")
print("no rules" if omitted.state == "unset" else f"rules are {omitted.state}")
