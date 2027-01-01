# SPDX-License-Identifier: MIT

"""Read DNS discovery and monitor choices in FAST template inputs."""

from bigip_control.document import DeviceLink, fast

DISCOVERY = {
    "tenant_name": "Example", "app_name": "resolver", "virtual_address": "192.0.2.53",
    "use_static_members": False, "use_sd": True,
    "service_discovery": [{
        "sd_type": "fqdn", "sd_host": "backend.example.test", "sd_port": 53,
        "sd_autoPopulate": True,
    }],
    "enable_monitor": True,
    "monitor_queryName": "ready.example.test", "monitor_queryType": "aaaa",
    "monitor_interval": 15,
}
STATIC = {
    "tenant_name": "Example", "app_name": "static", "virtual_address": "192.0.2.54",
    "enable_monitor": True, "make_monitor": False, "monitor_name": "/Common/verify-dns",
    "pool_members": [{"serverAddresses": ["198.51.100.53"], "servicePort": 53}],
}


def read_input(parameters: dict) -> fast.DnsParameters:
    # Read the parameters of the FAST template and check them against its schema. This connects to
    # no device.
    document = fast.parse({"name": "bigip-fast-templates/dns", "parameters": parameters})
    assert not document.findings
    definition = document.root
    assert isinstance(definition, fast.FastApplicationDefinitionBigipFastTemplatesDns)
    dns = definition.parameters
    assert isinstance(dns, fast.DnsParameters)
    return dns


def read_discovery(dns: fast.DnsParameters) -> None:
    assert dns.use_sd and not dns.use_static_members and dns.service_discovery is not None
    # The device gets the servers from a DNS name.
    (discovery,) = dns.service_discovery
    assert isinstance(discovery, fast.DnsParametersServiceDiscovery)
    assert discovery.sd_type == fast.DnsParametersServiceDiscoverySdType.FQDN
    assert (discovery.sd_host, discovery.sd_port) == ("backend.example.test", 53)
    assert discovery.sd_auto_populate is True
    print(f"Discovery {discovery.sd_type}: {discovery.sd_host}:{discovery.sd_port}; auto populate")


def read_new_monitor(dns: fast.DnsParameters) -> None:
    # The template makes a new monitor, which asks for this name.
    assert dns.virtual_port == 53 and dns.enable_monitor and dns.make_monitor
    assert dns.monitor_query_name == "ready.example.test"
    assert dns.monitor_query_type == fast.DnsParametersMonitorQueryType.AAAA
    assert dns.monitor_interval == 15
    print(f"DNS listener {dns.virtual_address}:{dns.virtual_port}; requested monitor {dns.monitor_query_type} "
          f"{dns.monitor_query_name} every {dns.monitor_interval} s")


def read_static(dns: fast.DnsParameters) -> None:
    assert dns.enable_monitor and not dns.make_monitor and not dns.use_sd
    # Here the template uses a monitor that is already on the device, and a fixed list of servers.
    monitor = dns.monitor_name
    assert isinstance(monitor, DeviceLink)
    assert monitor.path == "/Common/verify-dns" and monitor.kinds == ("ltm/monitor/dns",)
    assert dns.use_static_members and dns.pool_members is not None
    (member,) = dns.pool_members
    assert isinstance(member, fast.DnsParametersPoolMembers)
    assert tuple(map(str, member.server_addresses)) == ("198.51.100.53",) and member.service_port == 53
    print(f"Static member {member.server_addresses[0]}:{member.service_port}; existing monitor {monitor.path}")


if __name__ == "__main__":
    dns = read_input(DISCOVERY)
    read_discovery(dns)
    read_new_monitor(dns)
    read_static(read_input(STATIC))
