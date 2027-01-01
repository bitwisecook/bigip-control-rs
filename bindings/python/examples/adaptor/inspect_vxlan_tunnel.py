# SPDX-License-Identifier: MIT

"""Read a saved VXLAN tunnel or preview a description draft locally."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device, Transaction
from bigip_control.errors import UnsupportedError
from bigip_control.model import net

CONFIGURATION = """
net tunnels vxlan /Common/vxlan-parent {
    port 4789
    flooding-type multicast
    encapsulation-type vxlan
}
net tunnels vxlan /Common/vxlan-example {
    defaults-from /Common/vxlan-parent
    port 8472
    flooding-type multipoint
    encapsulation-type vxlan
}
net tunnels tunnel /Common/service-overlay {
    profile /Common/vxlan-example
    local-address 192.0.2.10
    remote-address 192.0.2.11
    key 230
    mtu 1450
    description "Saved overlay"
}
"""


def inspect_tunnel(device: Device) -> net.TunnelsTunnel:
    # A tunnel has two end points. For VXLAN, the key is the network identifier.
    key = device.key(net.TunnelsTunnel, "/Common/service-overlay")
    tunnel = device.load(keys=[key]).get(key)
    assert isinstance(tunnel, net.TunnelsTunnel)
    assert (str(tunnel.local_address), str(tunnel.remote_address)) == ("192.0.2.10", "192.0.2.11")
    assert (tunnel.key, tunnel.mtu) == (230, 1450)
    print(f"Tunnel {tunnel.name}: {tunnel.local_address} to {tunnel.remote_address}; key {tunnel.key}, MTU {tunnel.mtu}")
    return tunnel


def inspect_profile(device: Device, tunnel: net.TunnelsTunnel) -> net.TunnelsVxlan:
    links = tunnel.links
    assert isinstance(links, net.TunnelsTunnelLinks)
    # The tunnel names a profile. Load again with the link to read the port and the flooding type.
    profile_link = links.profile
    assert profile_link.name == "/Common/vxlan-example" and profile_link.reason == "not-loaded"
    key = device.key(net.TunnelsTunnel, tunnel.name)
    followed = device.load(keys=[key], follow=["profile"]).get(key)
    assert isinstance(followed, net.TunnelsTunnel)
    profile = followed.profile
    assert isinstance(profile, net.TunnelsVxlan)
    assert profile.name == profile_link.name and profile.port == 8472
    assert profile.flooding_type == net.TunnelsVxlanFloodingType.MULTIPOINT
    assert profile.encapsulation_type == net.TunnelsVxlanEncapsulationType.VXLAN
    print(f"Profile {profile.name}: {profile.encapsulation_type}, port {profile.port}, {profile.flooding_type}")
    return profile


def inspect_parent(device: Device, profile: net.TunnelsVxlan) -> None:
    key = device.key(net.TunnelsVxlan, profile.name)
    saved = device.load(keys=[key]).get(key)
    assert isinstance(saved, net.TunnelsVxlan)
    links = saved.links
    assert isinstance(links, net.TunnelsVxlanLinks)
    # The profile names its parent. The profile has its own port, so the port of the parent has no
    # effect.
    parent_link = links.defaults_from
    assert parent_link.name == "/Common/vxlan-parent" and parent_link.reason == "not-loaded"
    followed = device.load(keys=[key], follow=["defaults-from"]).get(key)
    assert isinstance(followed, net.TunnelsVxlan)
    parent = followed.defaults_from
    assert isinstance(parent, net.TunnelsVxlan) and parent.name == parent_link.name and parent.port == 4789
    assert followed.port == 8472
    print(f"VXLAN parent {parent.name}: port {parent.port}; child port {followed.port}")


def check_description_preview(tx: Transaction, operation: str) -> None:
    # Load the present state. The preview shows one change from the saved text.
    tx.load(timeout=10)
    preview = tx.preview()
    (change,) = preview.changes
    assert change["path"] == ["description"] and change["before"] == "Saved overlay"
    assert change["edit"]["op"] == operation
    assert len(preview.units) == 1 and not preview.blocker_codes
    try:
        # An archive is read-only, so the check refuses the change.
        tx.qualify()
    except UnsupportedError as error:
        assert error.code == "bigip.qualify.read-only"
        print(f"Description {operation}: {len(preview.units)} preview unit; qualification {error.code}")
    else:
        raise AssertionError("Expected the fixture archive to refuse qualification")


def preview_description_changes(device: Device) -> None:
    key = device.key(net.TunnelsTunnel, "/Common/service-overlay")
    tunnel = device.load(keys=[key]).get(key)
    assert isinstance(tunnel, net.TunnelsTunnel) and tunnel.description == "Saved overlay"

    tx = device.transaction()
    draft = tx.edit(tunnel)
    assert isinstance(draft, net.TunnelsTunnelEdit)
    # Put a new text in a draft.
    draft.description = "Reviewed overlay"
    assert draft.description == "Reviewed overlay"
    check_description_preview(tx, "set")

    tx = device.transaction()
    draft = tx.edit(tunnel)
    assert isinstance(draft, net.TunnelsTunnelEdit)
    # Clear the text in another draft. To clear a field is different from an empty text.
    draft.clear_description()
    assert draft.description is None
    check_description_preview(tx, "clear")

    # Load the tunnel again. The archive has its first text.
    observed = device.load(keys=[key]).get(key)
    assert isinstance(observed, net.TunnelsTunnel) and observed.description == "Saved overlay"
    print(f"Observed description: {observed.description}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preview-description", action="store_true", help="review set and clear in an archive")
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        path = Path(directory) / "vxlan.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            if args.preview_description:
                preview_description_changes(device)
            else:
                inspect_parent(device, inspect_profile(device, inspect_tunnel(device)))
