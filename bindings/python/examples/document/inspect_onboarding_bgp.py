# SPDX-License-Identifier: MIT

"""Read BGP settings, redistribution and local native projection."""

from bigip_control.document import DeviceLink, onboarding
from bigip_control.errors import NotLoadedError
from bigip_control.model import net

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "reviewMap": {"class": "RouteMap", "entries": [{"name": 10, "action": "permit"}]},
        "reviewBgp": {
            "class": "RoutingBGP", "localAS": 64512, "routerId": "192.0.2.50", "routeDomain": "0",
            "holdTime": 120, "keepAlive": 40,
            "addressFamilies": [{"internetProtocol": "ipv4", "redistributionList": [
                {"routingProtocol": "static", "routeMap": "reviewMap"},
            ]}],
            "gracefulRestart": {"gracefulResetEnabled": True, "restartTime": 45, "stalePathTime": 180},
        },
    },
}


def inspect_redistribution(bgp: onboarding.RoutingBgp) -> None:
    assert bgp.address_families is not None
    (family,) = bgp.address_families
    assert isinstance(family, onboarding.RoutingBgpAddressFamilies)
    assert family.internet_protocol == onboarding.RoutingBgpAddressFamiliesInternetProtocol.IPV4
    assert family.redistribution_list is not None
    # BGP sends the static routes too, and the route map selects them.
    (rule,) = family.redistribution_list
    assert isinstance(rule, onboarding.RoutingBgpAddressFamiliesRedistributionList)
    assert rule.routing_protocol == onboarding.RoutingBgpAddressFamiliesRedistributionListRoutingProtocol.STATIC
    route_map = rule.route_map
    assert isinstance(route_map, onboarding.RouteMap)
    assert route_map.entries is not None and route_map.entries[0].name == 10
    print(f"Declared {family.internet_protocol} redistribution: {rule.routing_protocol}; route map entry {route_map.entries[0].name}")


def inspect_restart(bgp: onboarding.RoutingBgp) -> None:
    restart = bgp.graceful_restart
    assert isinstance(restart, onboarding.RoutingBgpGracefulRestart)
    # The neighbours keep the routes while the BGP process starts again.
    assert restart.graceful_reset_enabled is True
    assert (restart.restart_time, restart.stale_path_time) == (45, 180)
    print(f"Graceful restart: reset {restart.graceful_reset_enabled}, restart {restart.restart_time} s, stale path {restart.stale_path_time} s")


def inspect_settings(bgp: onboarding.RoutingBgp) -> net.RoutingBgp:
    assert (bgp.local_as, bgp.router_id) == (64512, "192.0.2.50")
    assert (bgp.hold_time, bgp.keep_alive) == (120, 40)
    # The native object has the same values.
    native = bgp.object
    assert isinstance(native, net.RoutingBgp)
    assert (native.local_as, str(native.router_id)) == (bgp.local_as, bgp.router_id)
    assert (native.hold_time, native.keep_alive) == (bgp.hold_time, bgp.keep_alive)
    print(f"BGP AS {native.local_as}, router {native.router_id}; hold {native.hold_time}, keepalive {native.keep_alive}")
    return native


def inspect_domain(bgp: onboarding.RoutingBgp, native: net.RoutingBgp) -> None:
    declared = bgp.route_domain
    assert isinstance(declared, DeviceLink)
    references = native.links
    assert isinstance(references, net.RoutingBgpLinks)
    # The route domain is on the device, so the link has only its name.
    link = references.route_domain
    assert link.name == declared.path == "/Common/0" and link.reason == "not-loaded"
    try:
        _ = native.route_domain
    except NotLoadedError as error:
        assert error.code == "bigip.view.not-loaded"
        print(f"Route domain {link.name}: {error.code}")
    else:
        raise AssertionError("Expected the fixture BGP route domain to be unloaded")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    bgp = document.at("/Common/reviewBgp")
    assert isinstance(bgp, onboarding.RoutingBgp)
    inspect_redistribution(bgp)
    inspect_restart(bgp)
    inspect_domain(bgp, inspect_settings(bgp))
