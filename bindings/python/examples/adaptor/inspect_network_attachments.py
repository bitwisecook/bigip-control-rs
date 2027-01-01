# SPDX-License-Identifier: MIT

"""Read saved self IP and trunk references with explicit link loads."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.errors import NotLoadedError
from bigip_control.model import auth, net, sys

CONFIGURATION = """
net trunk uplink {
    interfaces { 1.1 1.2 }
    lacp enabled
    lacp-mode active
    cfg-mbr-count 2
}
net interface 1.1 {
    if-index 11
}
net interface 1.2 {
    if-index 12
}
auth partition Common {
    description "Shared partition"
    default-route-domain 0
}
sys application service /Common/demo.app/demo {
    description "Saved deployment"
    strict-updates enabled
}
net vlan /Common/application {
    tag 230
    app-service /Common/demo.app/demo
    tm-partition Common
}
net self /Common/app-self {
    address 192.0.2.7/24
    vlan /Common/application
}
"""


def inspect_self_vlan(device: Device) -> None:
    key = device.key(net.Self, "/Common/app-self")
    # Load the self IP address. It has the name of its VLAN only.
    self_ip = device.load(keys=[key]).get(key)
    assert isinstance(self_ip, net.Self) and str(self_ip.address) == "192.0.2.7/24"
    links = self_ip.links
    assert isinstance(links, net.SelfLinks)
    named = links.vlan
    assert named.name == "/Common/application" and named.reason == "not-loaded"
    # Follow the link to get the VLAN as an object.
    followed = device.load(keys=[key], follow=["vlan"]).get(key)
    assert isinstance(followed, net.Self)
    vlan = followed.vlan
    assert isinstance(vlan, net.Vlan) and vlan.name == named.name and vlan.tag == 230
    print(f"Self IP {self_ip.address}: {vlan.name} ({named.reason} before follow), VLAN tag {vlan.tag}")


def inspect_vlan_references(device: Device) -> None:
    key = device.key(net.Vlan, "/Common/application")
    # An object can also belong to an application service, and it is always in a partition.
    vlan = device.load(keys=[key]).get(key)
    assert isinstance(vlan, net.Vlan)
    links = vlan.links
    assert isinstance(links, net.VlanLinks)
    partition_link, service_link = links.tm_partition, links.app_service
    assert partition_link.name == "/Common/Common" and partition_link.reason == "not-loaded"
    assert service_link.name == "/Common/demo.app/demo" and service_link.reason == "not-loaded"
    followed = device.load(keys=[key], follow=["tm-partition", "app-service"]).get(key)
    assert isinstance(followed, net.Vlan)
    partition = followed.tm_partition
    service = followed.app_service
    assert isinstance(partition, auth.Partition)
    assert partition.name == "Common" and partition.description == "Shared partition"
    assert partition.default_route_domain == 0
    assert isinstance(service, sys.ApplicationService)
    assert service.name == service_link.name
    try:
        # The library could not parse the description in this file. A typed read gives an error
        # and not an empty text.
        _ = service.description
    except NotLoadedError as error:
        assert error.code == "bigip.view.not-loaded"
        print(f"VLAN {vlan.name}: partition {partition.name}, route domain {partition.default_route_domain}; "
              f"application {service.name}, description {error.code}")
    else:
        raise AssertionError("Expected the fixture archive to leave the service description opaque")


def inspect_trunk_interfaces(device: Device) -> None:
    key = device.key(net.Trunk, "uplink")
    # A trunk joins interfaces into one link. LACP finds an interface that does not work.
    trunk = device.load(keys=[key]).get(key)
    assert isinstance(trunk, net.Trunk) and trunk.cfg_mbr_count == 2
    assert trunk.lacp is True and trunk.lacp_mode == net.TrunkLacpMode.ACTIVE
    links = trunk.links
    assert isinstance(links, net.TrunkLinks)
    named = links.interfaces
    assert tuple(item.name for item in named) == ("/Common/1.1", "/Common/1.2")
    assert all(item.reason == "not-loaded" for item in named)
    followed = device.load(keys=[key], follow=["interfaces"]).get(key)
    assert isinstance(followed, net.Trunk)
    interfaces = tuple(followed.interfaces)
    assert all(isinstance(interface, net.Interface) for interface in interfaces)
    assert tuple((interface.name, interface.if_index) for interface in interfaces) == (("1.1", 11), ("1.2", 12))
    values = ", ".join(f"{interface.name} if-index {interface.if_index}" for interface in interfaces)
    print(f"Trunk {trunk.name}: LACP {trunk.lacp_mode}; configured {trunk.cfg_mbr_count}; {values}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "network.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_self_vlan(device)
            inspect_vlan_references(device)
            inspect_trunk_interfaces(device)
