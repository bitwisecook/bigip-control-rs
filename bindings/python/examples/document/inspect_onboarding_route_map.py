# SPDX-License-Identifier: MIT

"""Follow declared route map matches and inspect the local native projection."""

from bigip_control.document import DeviceLink, onboarding
from bigip_control.errors import NotLoadedError
from bigip_control.model import net

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "approvedIpv4": {"class": "RoutingPrefixList", "entries": [
            {"name": 10, "action": "permit", "prefix": "192.0.2.0/24"},
        ]},
        "approvedIpv6": {"class": "RoutingPrefixList", "entries": [
            {"name": 10, "action": "permit", "prefix": "2001:db8:20::/64"},
        ]},
        "review": {"class": "RouteMap", "routeDomain": "0", "entries": [
            {"name": 10, "action": "permit", "match": {
                "ipv4": {"address": {"prefixList": "approvedIpv4"}},
                "ipv6": {"nextHop": {"prefixList": "approvedIpv6"}},
            }},
            {"name": 20, "action": "deny"},
        ]},
    },
}


def inspect_entries(route: onboarding.RouteMap) -> onboarding.RouteMapEntries:
    assert route.entries is not None
    # A route map has numbered entries. The device uses the first one that matches.
    first, last = route.entries
    assert isinstance(first, onboarding.RouteMapEntries)
    assert first.name == 10 and first.action == onboarding.RouteMapEntriesAction.PERMIT
    assert last.name == 20 and last.action == onboarding.RouteMapEntriesAction.DENY
    assert last.match is None
    print(f"Declared entries: {first.name} {first.action}, {last.name} {last.action}")
    return first


def inspect_prefix(match: onboarding.RouteMapPrefixMatch, expected: str) -> str:
    # Follow the reference from the match to the prefix list.
    prefix_list = match.prefix_list
    assert isinstance(prefix_list, onboarding.RoutingPrefixList)
    assert prefix_list.entries is not None
    (item,) = prefix_list.entries
    assert isinstance(item, onboarding.RoutingPrefixListEntries)
    assert item.action == onboarding.RoutingPrefixListEntriesAction.PERMIT
    prefix = str(item.prefix)
    assert prefix == expected
    return prefix


def inspect_matches(entry: onboarding.RouteMapEntries) -> None:
    match = entry.match
    assert isinstance(match, onboarding.RouteMapEntriesMatch)
    # The entry can match the address of a route, or its next hop.
    ipv4 = match.ipv4
    ipv6 = match.ipv6
    assert isinstance(ipv4, onboarding.RouteMapFamilyMatch)
    assert isinstance(ipv6, onboarding.RouteMapFamilyMatch)
    assert isinstance(ipv4.address, onboarding.RouteMapPrefixMatch)
    assert isinstance(ipv6.next_hop, onboarding.RouteMapPrefixMatch)
    address = inspect_prefix(ipv4.address, "192.0.2.0/24")
    next_hop = inspect_prefix(ipv6.next_hop, "2001:db8:20::/64")
    print(f"Prefix matches: IPv4 address {address}, IPv6 next hop {next_hop}")


def inspect_projection(route: onboarding.RouteMap) -> None:
    native = route.object
    assert isinstance(native, net.RoutingRouteMap)
    # The native object has the same entries, with the number as their name.
    native_first = native.entries["10"]
    native_last = native.entries["20"]
    assert isinstance(native_first, net.RoutingRouteMapEntry)
    assert native_first.action == "permit" and native_last.action == "deny"
    print(f"Projected {native.name}: 10 {native_first.action}, 20 {native_last.action}")
    inspect_route_domain(route, native)


def inspect_route_domain(route: onboarding.RouteMap, native: net.RoutingRouteMap) -> None:
    domain = route.route_domain
    assert isinstance(domain, DeviceLink)
    links = native.links
    assert isinstance(links, net.RoutingRouteMapLinks)
    # The route domain is on the device, so the link has only its name.
    relation = links.route_domain
    assert relation.name == domain.path == "/Common/0" and relation.reason == "not-loaded"
    try:
        _ = native.route_domain
    except NotLoadedError as error:
        assert error.code == "bigip.view.not-loaded"
        print(f"Route domain {relation.name}: {error.code}")
    else:
        raise AssertionError("Expected the fixture route-domain reference to be unloaded")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    route_map = document.at("/Common/review")
    assert isinstance(route_map, onboarding.RouteMap)
    inspect_matches(inspect_entries(route_map))
    inspect_projection(route_map)
