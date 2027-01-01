# SPDX-License-Identifier: MIT

"""Compare two listeners' saved destinations and read their virtual address."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import cm, ltm

CONFIGURATION = """
ltm virtual-address /Common/192.0.2.7%2 {
    address 192.0.2.7%2
    mask 255.255.255.255
    traffic-group /Common/blue-traffic
}
ltm virtual /Common/checkout {
    destination /Common/192.0.2.7%2:443
}
ltm virtual /Common/health {
    destination /Common/192.0.2.7%2:8443
}
cm traffic-group /Common/blue-traffic {
    auto-failback-enabled false
}
"""
ADDRESS = "/Common/192.0.2.7%2"


def compare_listeners(device: Device) -> None:
    # Load all the virtual servers. Two of them use one address with different ports. `%2` is the
    # route domain.
    view = device.load(ltm.Virtual)
    checkout = view.get(ltm.Virtual, "/Common/checkout")
    health = view.get(ltm.Virtual, "/Common/health")
    assert checkout is not None and health is not None
    checkout_destination = checkout.destination
    health_destination = health.destination
    assert checkout_destination is not None and health_destination is not None
    assert checkout_destination.ip == health_destination.ip
    assert checkout_destination.route_domain == health_destination.route_domain == 2
    assert (checkout_destination.port, health_destination.port) == (443, 8443)
    print(f"Two saved destinations: {checkout_destination}, {health_destination}")


def inspect_address(device: Device) -> None:
    # BIG-IP keeps the address as an object of its own, which the two virtual servers share.
    view = device.load(ltm.VirtualAddress, ADDRESS)
    address = view.get(ltm.VirtualAddress, ADDRESS)
    assert address is not None
    assert str(address.address) == "192.0.2.7%2" and str(address.mask) == "255.255.255.255"
    links: ltm.VirtualAddressLinks = address.links
    group = links.traffic_group
    assert group.name == "/Common/blue-traffic" and group.reason == "not-loaded"
    print(f"Virtual address {address.address}; traffic group {group.name} {group.reason}")


def follow_traffic_group(device: Device) -> None:
    # Follow the link. The traffic group moves the address to the other device at a failover.
    view = device.load(ltm.VirtualAddress, ADDRESS, follow=["traffic_group"])
    address = view.get(ltm.VirtualAddress, ADDRESS)
    assert address is not None
    group = address.links.traffic_group
    assert group.reason is None
    target = group.get()
    assert isinstance(target, cm.TrafficGroup) and target.name == "/Common/blue-traffic"
    assert target.auto_failback_enabled == "false"
    print(f"Followed traffic group {target.name}; auto-failback {target.auto_failback_enabled}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "address.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            compare_listeners(device)
            inspect_address(device)
            follow_traffic_group(device)
