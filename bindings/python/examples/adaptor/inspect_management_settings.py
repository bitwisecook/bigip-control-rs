# SPDX-License-Identifier: MIT

"""Inspect saved management routes, resolver configuration and time sources."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import net, sys

CONFIGURATION = """
sys management-ip 198.51.100.7/24 {
    mtu 1500
}
sys management-route support {
    gateway 198.51.100.1
    network 203.0.113.0/24
}
net route /Common/application {
    gw 192.0.2.1
    network 203.0.113.0/24
}
sys dns {
    name-servers { 192.0.2.53 198.51.100.53 }
    search { example.test lab.example.test }
}
sys ntp {
    servers { time-a.example.test time-b.example.test }
    timezone UTC
}
"""


def inspect_management_route(device: Device) -> None:
    # The same network has two routes. One is for the management port, and the other is for the
    # traffic.
    address = device.key(sys.ManagementIp, "198.51.100.7/24")
    support = device.key(sys.ManagementRoute, "/Common/support")
    application = device.key(net.Route, "/Common/application")
    view = device.load(keys=[address, support, application])
    management_address = view.get(address)
    management_route = view.get(support)
    application_route = view.get(application)
    assert management_address is not None and management_address.mtu == 1500
    assert management_route is not None and application_route is not None
    assert str(management_route.network) == str(application_route.network) == "203.0.113.0/24"
    assert str(management_route.gateway) == "198.51.100.1"
    assert str(application_route.gw) == "192.0.2.1"
    print(f"Management address {management_address.name}; MTU {management_address.mtu}")
    print(f"Management route: {management_route.network} via {management_route.gateway}")
    print(f"Traffic route: {application_route.network} via {application_route.gw}")


def inspect_resolvers(device: Device) -> None:
    # The device has one object for its resolvers, so the name is empty.
    key = device.key(sys.Dns, "")
    dns = device.load(keys=[key]).get(key)
    assert isinstance(dns, sys.Dns) and dns.name == ""
    servers = tuple(map(str, dns.name_servers))
    assert servers == ("192.0.2.53", "198.51.100.53")
    assert dns.search == ("example.test", "lab.example.test")
    print(f"Resolvers: {', '.join(servers)}; search: {', '.join(dns.search)}")


def inspect_time_sources(device: Device) -> None:
    # The time servers are names here. A device must resolve them before it can use them.
    key = device.key(sys.Ntp, "")
    ntp = device.load(keys=[key]).get(key)
    assert isinstance(ntp, sys.Ntp) and ntp.name == ""
    assert ntp.servers == ("time-a.example.test", "time-b.example.test")
    assert ntp.timezone == "UTC"
    print(f"Time sources: {', '.join(ntp.servers)}; zone {ntp.timezone}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "management.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_management_route(device)
            inspect_resolvers(device)
            inspect_time_sources(device)
