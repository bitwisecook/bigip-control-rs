# SPDX-License-Identifier: MIT

"""Inspect a saved device group, members and peer addresses."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device, UnsupportedError
from bigip_control.model import cm

CONFIGURATION = """
cm device /Common/east.example.test {
    hostname east.example.test
    configsync-ip 192.0.2.10
    management-ip 198.51.100.10
}
cm device /Common/west.example.test {
    hostname west.example.test
    configsync-ip 192.0.2.20
    management-ip 198.51.100.20
}
cm device-group /Common/core {
    type sync-failover
    auto-sync disabled
    devices {
        /Common/east.example.test {
            set-sync-leader yes
        }
        /Common/west.example.test {
            set-sync-leader no
        }
    }
}
"""


def inspect_group(device: Device) -> cm.DeviceGroup:
    # Load the device group. It tells how the devices synchronise and which devices are members.
    view = device.load(cm.DeviceGroup, "/Common/core")
    group = view.get(cm.DeviceGroup, "/Common/core")
    assert group is not None
    assert group.type == cm.DeviceGroupType.SYNC_FAILOVER and group.auto_sync is False
    assert set(group.devices) == {"/Common/east.example.test", "/Common/west.example.test"}
    print(f"Saved device group: {group.type}; auto-sync {group.auto_sync}; {len(group.devices)} peers")
    return group


def inspect_members(group: cm.DeviceGroup) -> cm.DeviceGroupDevice:
    # Read the members by name. One of them is the leader for the synchronisation.
    east = group.devices["/Common/east.example.test"]
    west = group.devices["/Common/west.example.test"]
    assert isinstance(east, cm.DeviceGroupDevice) and isinstance(west, cm.DeviceGroupDevice)
    assert east.set_sync_leader is True and west.set_sync_leader is False
    print(f"Configured sync leader: {east.name}")
    return east


def inspect_device(device: Device, member: cm.DeviceGroupDevice) -> None:
    # Load the device object of that member. It has the addresses for ConfigSync and for
    # management.
    view = device.load(cm.DeviceObject, member.name)
    peer = view.get(cm.DeviceObject, member.name)
    assert peer is not None and peer.hostname == "east.example.test"
    assert str(peer.configsync_ip) == "192.0.2.10" and str(peer.management_ip) == "198.51.100.10"
    print(f"Saved peer addresses: ConfigSync {peer.configsync_ip}; management {peer.management_ip}")
    # A file cannot tell which device is active. The library raises an error and does not guess.
    # Ask a live device for the state.
    try:
        state = peer.failover_state
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print("Failover state: not in the saved file")
    else:
        raise AssertionError(f"expected no state from a saved file, got {state}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "device-group.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            group = inspect_group(device)
            member = inspect_members(group)
            inspect_device(device, member)
