# SPDX-License-Identifier: MIT

"""Inspect saved VLAN interface assignments and the interface objects they name."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import net

CONFIGURATION = """
net vlan /Common/edge-net {
    tag 230
    interfaces {
        1.1 {
            tagged
        }
        1.2 {
            untagged
        }
    }
}
net interface 1.1 {
    if-index 11
}
net interface 1.2 {
    if-index 12
}
"""


def inspect_vlan_attachment(device: Device) -> net.VlanInterface:
    path = "/Common/edge-net"
    # Load the VLAN. Each entry tells if the interface sends the packets with a VLAN tag.
    view = device.load(net.Vlan, path)
    vlan = view.get(net.Vlan, path)
    assert vlan is not None and vlan.tag == 230
    tagged = vlan.interfaces["1.1"]
    untagged = vlan.interfaces["1.2"]
    assert isinstance(tagged, net.VlanInterface) and isinstance(untagged, net.VlanInterface)
    assert tagged.tagged is True and tagged.untagged is False
    assert untagged.tagged is False and untagged.untagged is True
    print(f"VLAN {vlan.tag}: {tagged.name} tagged, {untagged.name} untagged")
    return tagged


def inspect_interface(device: Device, attachment: net.VlanInterface) -> None:
    # The entry has the name of the interface. Load that interface to read its own facts.
    view = device.load(net.Interface, attachment.name)
    interface = view.get(net.Interface, attachment.name)
    assert interface is not None and interface.if_index == 11
    print(f"Saved interface {interface.name}: if-index {interface.if_index}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "vlan.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            attachment = inspect_vlan_attachment(device)
            inspect_interface(device, attachment)
