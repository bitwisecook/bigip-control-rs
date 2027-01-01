# SPDX-License-Identifier: MIT

"""Read saved routes that refer to a VLAN group or a gateway pool."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm, net

CONFIGURATION = """
net vlan /Common/application {
    tag 230
}
net vlan /Common/edge {
    tag 231
}
net vlan-group /Common/paired {
    members { /Common/application /Common/edge }
    mode transparent
}
net route /Common/through-group {
    network 203.0.113.0/24
    interface /Common/paired
}
net route /Common/through-pool {
    network 192.0.2.0/24
    pool /Common/gateways
}
ltm pool /Common/gateways {
    description "Saved gateways"
}
"""


def inspect_group_route(device: Device) -> net.VlanGroup:
    key = device.key(net.Route, "/Common/through-group")
    # A route can send its traffic to a VLAN or to a VLAN group. Load the route without that
    # object.
    route = device.load(keys=[key]).get(key)
    assert isinstance(route, net.Route) and str(route.network) == "203.0.113.0/24"
    links = route.links
    assert isinstance(links, net.RouteLinks)
    attachment = links.interface
    assert attachment.name == "/Common/paired" and attachment.reason == "not-loaded"
    # Follow the link. The object has its own class, so the program sees that it is a group.
    followed = device.load(keys=[key], follow=["interface"]).get(key)
    assert isinstance(followed, net.Route)
    group = followed.interface
    assert isinstance(group, net.VlanGroup) and group.name == attachment.name
    assert group.mode == net.VlanGroupMode.TRANSPARENT
    print(f"Route {route.network} via {group.name}; VLAN group mode {group.mode}")
    return group


def inspect_group_members(device: Device, group: net.VlanGroup) -> None:
    key = device.key(net.VlanGroup, group.name)
    # The members of a group can be VLANs or tunnels. `member_targets` gives links to both kinds.
    observed = device.load(keys=[key]).get(key)
    assert isinstance(observed, net.VlanGroup)
    shallow_links = observed.links
    assert isinstance(shallow_links, net.VlanGroupLinks)
    configured = shallow_links.member_targets
    assert tuple(member.name for member in configured) == ("/Common/application", "/Common/edge")
    assert all(member.reason == "not-loaded" for member in configured)

    # Follow the members to read their tags.
    followed = device.load(keys=[key], follow=["members"]).get(key)
    assert isinstance(followed, net.VlanGroup)
    followed_links = followed.links
    assert isinstance(followed_links, net.VlanGroupLinks)
    resolved = followed_links.member_targets
    assert tuple(member.name for member in resolved) == tuple(member.name for member in configured)
    assert all(member.reason is None for member in resolved)
    vlans = tuple(member.get() for member in resolved)
    assert all(isinstance(vlan, net.Vlan) for vlan in vlans)
    assert tuple(vlan.tag for vlan in vlans) == (230, 231)
    assert tuple((vlan.name, vlan.tag) for vlan in followed.member_targets) == tuple(
        (vlan.name, vlan.tag) for vlan in vlans
    )
    print(f"Group members: {vlans[0].name} and {vlans[1].name}; followed VLAN tags {vlans[0].tag}, {vlans[1].tag}")


def inspect_pool_route(device: Device) -> None:
    key = device.key(net.Route, "/Common/through-pool")
    # This route uses a pool of gateways, and not one address.
    route = device.load(keys=[key]).get(key)
    assert isinstance(route, net.Route) and str(route.network) == "192.0.2.0/24"
    target = route.links.pool
    assert target.name == "/Common/gateways" and target.reason == "not-loaded"
    followed = device.load(keys=[key], follow=["pool"]).get(key)
    assert isinstance(followed, net.Route)
    pool = followed.pool
    assert isinstance(pool, ltm.Pool) and pool.name == target.name and pool.description == "Saved gateways"
    print(f"Route {route.network} via gateway pool {pool.name}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "routes.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_group_members(device, inspect_group_route(device))
            inspect_pool_route(device)
