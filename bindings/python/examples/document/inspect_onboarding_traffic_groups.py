# SPDX-License-Identifier: MIT

"""Read declared traffic group failback and MAC source settings."""

from bigip_control.document import DeviceLink, Document, onboarding
from bigip_control.errors import InvalidError, UnsupportedError
from bigip_control.model import cm

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "edgeTraffic": {
            "class": "TrafficGroup", "failoverMethod": "ha-order",
            "haOrder": ["site-a.example.test", "site-b.example.test"],
            "autoFailbackEnabled": True, "autoFailbackTime": 120, "haLoadFactor": 3,
        },
        "macFromPort": {
            "class": "MAC_Masquerade", "trafficGroup": "traffic-group-1", "source": {"interface": "1.1"},
        },
        "macWithDefault": {"class": "MAC_Masquerade", "source": {"interface": "1.2"}},
    },
}


def inspect_traffic_group(document: Document) -> None:
    group = document.at("/Common/edgeTraffic")
    assert isinstance(group, onboarding.TrafficGroup)
    assert group.failover_method == "ha-order" and group.auto_failback_enabled is True
    assert (group.auto_failback_time, group.ha_load_factor) == (120, 3)
    # The first device of this list that is available takes the traffic group.
    assert group.ha_order is not None
    paths = tuple(link.path for link in group.ha_order)
    assert paths == ("/Common/site-a.example.test", "/Common/site-b.example.test")
    assert all(link.kinds == ("cm/device",) for link in group.ha_order)
    native = group.object
    assert isinstance(native, cm.TrafficGroup) and native.name == "/Common/edgeTraffic"
    assert native.failover_method == cm.TrafficGroupFailoverMethod.HA_ORDER
    assert native.auto_failback_time == 120 and native.ha_load_factor == 3
    assert tuple(link.name for link in native.links.ha_order) == paths
    assert all(link.reason == "not-loaded" for link in native.links.ha_order)
    # This property is a word and not a boolean, because BIG-IP can have other words for it.
    flag = native.auto_failback_enabled
    assert flag is not None and str(flag) == "true" and flag.is_known
    print(f"Traffic group: {native.name}, {group.failover_method}, failback delay {group.auto_failback_time}")
    print(f"Declared order: {', '.join(paths)}; projected flag {flag} known {flag.is_known}")


def inspect_mac_source(document: Document) -> None:
    mac = document.at("/Common/macFromPort")
    assert isinstance(mac, onboarding.MacMasquerade)
    source = mac.source
    assert isinstance(source, onboarding.MacMasqueradeSource) and source.interface == "1.1"
    # This part gives a traffic group the MAC address of an interface.
    target = mac.traffic_group
    assert isinstance(target, DeviceLink)
    assert target.path == "/Common/traffic-group-1" and target.kinds == ("cm/traffic-group",)
    projected = mac.object
    assert isinstance(projected, cm.TrafficGroup) and projected.name == target.path
    try:
        # Only the device knows the MAC address of its interface, so a typed read gives an error.
        _ = projected.mac
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"MAC source: interface {source.interface}, target {target.path}; projected MAC {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit a resolved MAC address")


def inspect_default_group(document: Document) -> None:
    mac = document.at("/Common/macWithDefault")
    assert isinstance(mac, onboarding.MacMasquerade)
    target = mac.traffic_group
    assert isinstance(target, DeviceLink) and target.path == "/Common/traffic-group-1"
    try:
        # Without a traffic group in the declaration, the library does not know which native
        # object to make.
        _ = mac.object
    except InvalidError as error:
        assert error.code == "bigip.document.name"
        print(f"Default link: {target.path}; projection {error.code}")
    else:
        raise AssertionError("Expected this fixture projection to require an explicit name")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    inspect_traffic_group(document)
    inspect_mac_source(document)
    inspect_default_group(document)
