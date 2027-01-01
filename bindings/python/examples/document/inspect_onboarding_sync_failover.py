# SPDX-License-Identifier: MIT

"""Inspect declared sync and failover settings and their projection scope."""

from bigip_control.document import Document, onboarding
from bigip_control.errors import InvalidError
from bigip_control.model import cm

SAMPLE = {
    "class": "Device",
    "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "hostname": "review-a.example.test",
        "controlSync": {"class": "ConfigSync", "configsyncIp": "192.0.2.10"},
        "controlFailover": {
            "class": "FailoverUnicast",
            "addressPorts": [{"address": "192.0.2.20", "port": 1026}],
        },
        "multicastFailover": {
            "class": "FailoverMulticast",
            "address": "233.252.0.10",
            "interface": "1.1",
            "port": 1026,
        },
        "group": {
            "class": "DeviceGroup",
            "type": "sync-failover",
            "owner": "review-a.example.test",
            "members": ["review-a.example.test", "review-b.example.test"],
            "autoSync": False,
            "networkFailover": True,
        },
    },
}


def read_group(document: Document) -> None:
    group = document.at("/Common/group")
    assert isinstance(group, onboarding.DeviceGroup)
    assert group.type == onboarding.DeviceGroupType.SYNC_FAILOVER
    assert group.owner == "review-a.example.test"
    assert group.members == ("review-a.example.test", "review-b.example.test")
    print(f"Declared group: {group.type}; owner {group.owner}; members {', '.join(group.members)}")
    # The group is the same on each device, so the library can make its native object.
    projected = group.object
    assert isinstance(projected, cm.DeviceGroup)
    assert projected.name == "/Common/group" and projected.network_failover is True
    assert projected.auto_sync is False
    print(f"Projected group {projected.name}: network failover {projected.network_failover}; auto sync {projected.auto_sync}")


def require_device_identity(
    block: onboarding.ConfigSync | onboarding.FailoverUnicast | onboarding.FailoverMulticast,
) -> str:
    try:
        # An address for the synchronisation belongs to one device. The declaration does not name
        # that device, so the library refuses.
        _ = block.object
    except InvalidError as error:
        assert error.code == "bigip.document.device"
        return error.code
    raise AssertionError("Expected this local projection to require device identity")


def read_sync(document: Document) -> None:
    sync = document.at("/Common/controlSync")
    assert isinstance(sync, onboarding.ConfigSync)
    # The peers use this address to synchronise the configuration.
    assert str(sync.configsync_ip) == "192.0.2.10"
    print(f"Declared ConfigSync: {sync.configsync_ip}; projection {require_device_identity(sync)}")


def read_unicast(document: Document) -> None:
    unicast = document.at("/Common/controlFailover")
    assert isinstance(unicast, onboarding.FailoverUnicast)
    assert unicast.address_ports is not None
    # The devices send their failover state to this address.
    (endpoint,) = unicast.address_ports
    assert isinstance(endpoint, onboarding.FailoverUnicastAddressPorts)
    assert str(endpoint.address) == "192.0.2.20" and endpoint.port == 1026
    print(f"Declared failover unicast: {endpoint.address}:{endpoint.port}; projection {require_device_identity(unicast)}")


def read_multicast(document: Document) -> None:
    multicast = document.at("/Common/multicastFailover")
    assert isinstance(multicast, onboarding.FailoverMulticast)
    # They can also send it to a multicast address on one interface.
    assert (multicast.address, multicast.interface, multicast.port) == ("233.252.0.10", "1.1", 1026)
    print(
        f"Declared failover multicast: {multicast.address}:{multicast.port} on {multicast.interface}; "
        f"projection {require_device_identity(multicast)}"
    )


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(SAMPLE)
    assert not document.findings
    read_group(document)
    read_sync(document)
    read_unicast(document)
    read_multicast(document)
