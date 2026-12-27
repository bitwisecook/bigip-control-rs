# SPDX-License-Identifier: MIT

"""Read declared trunk and tunnel inputs and their local native projections."""

from bigip_control.document import DeviceLink, Document, onboarding
from bigip_control.document.onboarding import TrunkLacpMode as DeclaredTrunkMode
from bigip_control.errors import UnsupportedError
from bigip_control.model import net
from bigip_control.model.net import TrunkLacpMode as NativeTrunkMode

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "uplink": {
            "class": "Trunk", "interfaces": ["1.1", "1.2"], "lacpEnabled": True,
            "lacpMode": "active", "distributionHash": "src-dst-ipport",
        },
        "overlay": {
            "class": "Tunnel", "tunnelType": "vxlan", "localAddress": "192.0.2.10",
            "remoteAddress": "192.0.2.11", "key": 230, "mtu": 1450,
        },
        "transport": {
            "class": "Tunnel", "tunnelType": "gre", "localAddress": "192.0.2.10",
            "remoteAddress": "192.0.2.12", "key": 9, "mtu": 1476,
        },
    },
}


def inspect_trunk(document: Document) -> None:
    trunk = document.at("/Common/uplink")
    assert isinstance(trunk, onboarding.Trunk)
    assert trunk.lacp_enabled is True and trunk.lacp_mode == DeclaredTrunkMode.ACTIVE
    assert trunk.interfaces is not None
    assert all(isinstance(interface, DeviceLink) for interface in trunk.interfaces)
    interfaces = tuple(interface.path for interface in trunk.interfaces)
    assert interfaces == ("1.1", "1.2")
    assert all(interface.kinds == ("net/interface",) for interface in trunk.interfaces)
    native = trunk.object
    assert isinstance(native, net.Trunk) and native.name == "uplink"
    assert native.lacp is True and native.lacp_mode == NativeTrunkMode.ACTIVE
    assert native.distribution_hash == net.TrunkDistributionHash.SRC_DST_IPPORT
    links = native.links.interfaces
    assert tuple(link.name for link in links) == ("/Common/1.1", "/Common/1.2")
    assert all(link.reason == "not-loaded" for link in links)
    print(f"Trunk {native.name}: LACP {native.lacp_mode}; declared interfaces {', '.join(interfaces)}")


def inspect_tunnels(document: Document) -> None:
    overlay = document.at("/Common/overlay")
    transport = document.at("/Common/transport")
    assert isinstance(overlay, onboarding.TunnelVxlan) and isinstance(transport, onboarding.TunnelGre)
    assert overlay.tunnel_type == onboarding.TunnelTunnelType.VXLAN
    assert transport.tunnel_type == onboarding.TunnelTunnelType.GRE
    inspect_tunnel_projection(overlay)
    inspect_tunnel_projection(transport)


def inspect_tunnel_projection(tunnel: onboarding.Tunnel) -> None:
    native = tunnel.object
    assert isinstance(native, net.TunnelsTunnel)
    assert str(native.local_address) == str(tunnel.local_address)
    assert str(native.remote_address) == str(tunnel.remote_address)
    assert (native.key, native.mtu) == (tunnel.key, tunnel.mtu)
    try:
        _ = native.profile
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"{tunnel.tunnel_type}: {native.local_address} to {native.remote_address}; "
              f"key {native.key}, MTU {native.mtu}; profile {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit the tunnel profile")


if __name__ == "__main__":
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    inspect_trunk(document)
    inspect_tunnels(document)
