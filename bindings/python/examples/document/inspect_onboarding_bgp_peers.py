# SPDX-License-Identifier: MIT

"""Read a BGP neighbour, its declared peer group and native projected values."""

from bigip_control.document import onboarding
from bigip_control.model import net

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "inPolicy": {"class": "RouteMap", "entries": [{"name": 10, "action": "permit"}]},
        "outPolicy": {"class": "RouteMap", "entries": [{"name": 20, "action": "deny"}]},
        "reviewBgp": {
            "class": "RoutingBGP", "localAS": 64512, "routeDomain": "0",
            "neighbors": [{
                "address": "198.51.100.40", "peerGroup": "reviewPeers", "ebgpMultihop": 3,
                "addressFamilies": [{"internetProtocol": "ipv4", "asOverrideEnabled": True}],
            }],
            "peerGroups": [{
                "name": "reviewPeers", "remoteAS": 64513,
                "addressFamilies": [{"internetProtocol": "ipv4", "softReconfigurationInboundEnabled": True,
                    "routeMap": {"in": "inPolicy", "out": "outPolicy"}}],
            }],
        },
    },
}


def inspect_neighbor(bgp: onboarding.RoutingBgp) -> onboarding.RoutingBgpNeighbors:
    assert bgp.neighbors is not None
    # Follow the reference from the neighbour to its peer group.
    (neighbor,) = bgp.neighbors
    assert isinstance(neighbor, onboarding.RoutingBgpNeighbors)
    peer_group = neighbor.peer_group
    assert isinstance(peer_group, onboarding.RoutingBgpPeerGroups) and peer_group.name == "reviewPeers"
    assert str(neighbor.address) == "198.51.100.40" and neighbor.ebgp_multihop == 3
    print(f"Declared neighbour {neighbor.address}: group {peer_group.name}, multihop {neighbor.ebgp_multihop}")
    return neighbor


def inspect_neighbor_family(neighbor: onboarding.RoutingBgpNeighbors) -> None:
    assert neighbor.address_families is not None
    # A neighbour has settings for IPv4 and for IPv6.
    (family,) = neighbor.address_families
    assert isinstance(family, onboarding.RoutingBgpNeighborsAddressFamilies)
    assert family.internet_protocol == onboarding.RoutingBgpNeighborsAddressFamiliesInternetProtocol.IPV4
    assert family.as_override_enabled is True
    print(f"Neighbour family {family.internet_protocol}: AS override {family.as_override_enabled}")


def inspect_peer_family(neighbor: onboarding.RoutingBgpNeighbors) -> onboarding.RoutingBgpPeerGroupsAddressFamilies:
    peer = neighbor.peer_group
    assert isinstance(peer, onboarding.RoutingBgpPeerGroups)
    assert peer.remote_as == 64513 and peer.address_families is not None
    # The neighbour takes the settings of its group when it has none of its own.
    (group_family,) = peer.address_families
    assert isinstance(group_family, onboarding.RoutingBgpPeerGroupsAddressFamilies)
    assert group_family.internet_protocol == onboarding.RoutingBgpPeerGroupsAddressFamiliesInternetProtocol.IPV4
    assert group_family.soft_reconfiguration_inbound_enabled is True
    print(f"Peer group {peer.name}: remote AS {peer.remote_as}, {group_family.internet_protocol} inbound reconfiguration {group_family.soft_reconfiguration_inbound_enabled}")
    return group_family


def inspect_route_maps(group_family: onboarding.RoutingBgpPeerGroupsAddressFamilies) -> None:
    # One route map works on the routes that come in, and the other one on the routes that go out.
    maps = group_family.route_map
    assert isinstance(maps, onboarding.RoutingBgpPeerGroupsAddressFamiliesRouteMap)
    inbound, outbound = maps.in_, maps.out
    assert isinstance(inbound, onboarding.RouteMap) and inbound.entries is not None
    assert isinstance(outbound, onboarding.RouteMap) and outbound.entries is not None
    assert inbound.entries[0].name == 10 and outbound.entries[0].name == 20
    print(f"Route map entries: inbound {inbound.entries[0].name}, outbound {outbound.entries[0].name}")


def inspect_projection(bgp: onboarding.RoutingBgp) -> None:
    # Show the same facts as native objects. The library makes them from the declaration.
    native = bgp.object
    assert isinstance(native, net.RoutingBgp)
    native_neighbor = native.neighbor["198.51.100.40"]
    native_group = native.peer_group["reviewPeers"]
    assert isinstance(native_neighbor, net.RoutingBgpNeighbor) and native_neighbor.ebgp_multihop == 3
    assert isinstance(native_group, net.RoutingBgpPeerGroup) and native_group.remote_as == 64513
    assert native_neighbor.peer_group == native_group.name == "reviewPeers"
    print(f"Projected neighbour {native_neighbor.name}: group {native_neighbor.peer_group}, multihop {native_neighbor.ebgp_multihop}")
    print(f"Projected group {native_group.name}: remote AS {native_group.remote_as}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    bgp = document.at("/Common/reviewBgp")
    assert isinstance(bgp, onboarding.RoutingBgp)
    neighbor = inspect_neighbor(bgp)
    inspect_neighbor_family(neighbor)
    inspect_route_maps(inspect_peer_family(neighbor))
    inspect_projection(bgp)
