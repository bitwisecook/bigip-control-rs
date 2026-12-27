# SPDX-License-Identifier: MIT

"""Read saved routes that refer to a VLAN group or a gateway pool."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.errors import NotLoadedError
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
    route = device.load(keys=[key]).get(key)
    assert isinstance(route, net.Route) and str(route.network) == "203.0.113.0/24"
    links = route.links
    assert isinstance(links, net.RouteLinks)
    attachment = links.interface
    assert attachment.name == "/Common/paired" and attachment.reason == "not-loaded"
    followed = device.load(keys=[key], follow=["interface"]).get(key)
    assert isinstance(followed, net.Route)
    group = followed.interface
    assert isinstance(group, net.VlanGroup) and group.name == attachment.name
    assert group.mode == net.VlanGroupMode.TRANSPARENT
    print(f"Route {route.network} via {group.name}; VLAN group mode {group.mode}")
    return group


def inspect_group_members(device: Device, group: net.VlanGroup) -> None:
    key = device.key(net.VlanGroup, group.name)
    observed = device.load(keys=[key], follow=["members"]).get(key)
    assert isinstance(observed, net.VlanGroup)
    links = observed.links
    assert isinstance(links, net.VlanGroupLinks)
    member_links = links.members
    assert tuple(member.name for member in member_links) == ("/Common/application", "/Common/edge")
    tags = []
    for member in member_links:
        try:
            member.get()
        except NotLoadedError as error:
            assert error.code == "bigip.view.not-loaded"
        else:
            raise AssertionError("Expected the fixture's named member link to be unloaded")
        key = device.key(net.Vlan, member.name)
        vlan = device.load(keys=[key]).get(key)
        assert isinstance(vlan, net.Vlan)
        tags.append(vlan.tag)
    assert tags == [230, 231]
    print(f"Group members: {member_links[0].name} and {member_links[1].name}; separately loaded tags {tags[0]}, {tags[1]}")


def inspect_pool_route(device: Device) -> None:
    key = device.key(net.Route, "/Common/through-pool")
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
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_group_members(device, inspect_group_route(device))
            inspect_pool_route(device)
