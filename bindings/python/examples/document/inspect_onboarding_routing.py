# SPDX-License-Identifier: MIT

"""Follow routing objects and unresolved device references in local onboarding input."""

from bigip_control.document import DeviceLink, Document, onboarding
from bigip_control.model import net

SAMPLE = {
    "class": "Device",
    "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "transit": {
            "class": "VLAN",
            "tag": 230,
            "interfaces": [{"name": "1.1", "tagged": True}],
        },
        "underlay": {
            "class": "RouteDomain",
            "id": 2,
            "vlans": ["transit"],
            "parent": "/Common/0",
        },
        "gateway": {
            "class": "Route",
            "network": "192.0.2.0%2/24",
            "gw": "198.51.100.1%2",
        },
    },
}


def read_domain(declaration: Document) -> onboarding.RouteDomain:
    domain = declaration.at("/Common/underlay")
    assert isinstance(domain, onboarding.RouteDomain)
    assert domain.id == 2
    # The parent is on the device, and the VLAN is in the declaration.
    parent = domain.parent
    assert isinstance(parent, DeviceLink) and parent.path == "/Common/0"
    (vlan,) = domain.vlans
    assert isinstance(vlan, onboarding.Vlan) and vlan.tag == 230
    print(f"Declared domain {domain.id}: VLAN {vlan.tag}; parent reference {parent.path}")
    return domain


def read_interface(domain: onboarding.RouteDomain) -> None:
    (vlan,) = domain.vlans
    assert isinstance(vlan, onboarding.Vlan)
    # The VLAN uses an interface with tagged packets.
    (attachment,) = vlan.interfaces
    assert isinstance(attachment, onboarding.VlanInterfaces)
    interface = attachment.name
    assert isinstance(interface, DeviceLink) and interface.path == "1.1"
    assert attachment.tagged
    print(f"Declared VLAN interface {interface.path}: tagged")


def inspect_projection(domain: onboarding.RouteDomain) -> None:
    projected = domain.object
    assert isinstance(projected, net.RouteDomain) and projected.id == 2
    links = projected.links
    assert isinstance(links, net.RouteDomainLinks)
    # The native object has a link to the VLAN from the declaration, so the library can follow it.
    (vlan,) = links.vlans
    assert vlan.reason is None and vlan.get().tag == 230
    parent = links.parent_value
    assert parent.name == "/Common/0" and parent.reason == "not-loaded"
    print(f"Projected links: {vlan.name}; {parent.name} {parent.reason}")


def inspect_route(declaration: Document) -> onboarding.Route:
    route = declaration.at("/Common/gateway")
    assert isinstance(route, onboarding.Route)
    # The number after the percent sign is the route domain.
    assert str(route.network) == "192.0.2.0%2/24"
    assert str(route.gw) == "198.51.100.1%2"
    print(f"Declared route: {route.network} via {route.gw}")
    return route


def inspect_native_route(route: onboarding.Route) -> None:
    # The native object has the same addresses.
    projected = route.object
    assert isinstance(projected, net.Route) and projected.name == "/Common/gateway"
    assert str(projected.network) == str(route.network)
    assert str(projected.gw) == str(route.gw)
    print(f"Projected route: {projected.network} via {projected.gw}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    declaration = onboarding.parse(SAMPLE)
    assert not declaration.findings
    domain = read_domain(declaration)
    read_interface(domain)
    inspect_projection(domain)
    inspect_native_route(inspect_route(declaration))
