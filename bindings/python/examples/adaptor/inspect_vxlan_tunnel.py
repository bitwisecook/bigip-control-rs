# SPDX-License-Identifier: MIT

"""Read a saved tunnel and the configured VXLAN profile and parent."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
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
}
"""


def inspect_tunnel(device: Device) -> net.TunnelsTunnel:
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
    parent_link = links.defaults_from
    assert parent_link.name == "/Common/vxlan-parent" and parent_link.reason == "not-loaded"
    followed = device.load(keys=[key], follow=["defaults-from"]).get(key)
    assert isinstance(followed, net.TunnelsVxlan)
    parent = followed.defaults_from
    assert isinstance(parent, net.TunnelsVxlan) and parent.name == parent_link.name and parent.port == 4789
    assert followed.port == 8472
    print(f"VXLAN parent {parent.name}: port {parent.port}; child port {followed.port}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "vxlan.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_parent(device, inspect_profile(device, inspect_tunnel(device)))
