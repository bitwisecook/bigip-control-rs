# SPDX-License-Identifier: MIT

import sys
from bigip_control import ArchiveDriver, Connection
from bigip_control import adaptor

format_name, path = sys.argv[1:3]
driver = ArchiveDriver(Connection.file(path), format=format_name)
appliance = adaptor.Adaptor(driver=driver)
folder = sys.argv[3] if len(sys.argv) > 3 else "/Tenant/App"
virtual = appliance.virtual_server(f"{folder}/checkout")
print(virtual.destination)
pool = virtual.pool
if pool is None:
    raise ValueError(f"{virtual.path} has no default pool")
print(pool.path)
rule, = virtual.rules
print(rule.path)
print(rule.source)
configured, = pool.configured_endpoints
print(configured)
member, = pool.members
print(member.name)
print(member.endpoint)
print(pool.monitor_policy.mode)
monitor, = pool.monitors
print(monitor.monitor_type)
print(monitor.interval)
print(monitor.timeout)
wide_ip = appliance.wide_ip(f"{folder}/checkout.example.test")
dns_pool, = wide_ip.pools
print(dns_pool.path)
print(wide_ip.record_type)
print(dns_pool.record_type)
print(*dns_pool.member_names)
omitted = appliance.virtual_server(f"{folder}/without-rules")
print(omitted.observe("rule_paths").state.value)
