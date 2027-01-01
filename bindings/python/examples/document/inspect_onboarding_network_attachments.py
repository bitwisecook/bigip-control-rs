# SPDX-License-Identifier: MIT

"""Read declared trunk and tunnel inputs and their local native projections."""

from argparse import ArgumentParser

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


ADDITIONAL_TUNNELS = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "geneveReview": {
            "class": "Tunnel", "tunnelType": "geneve", "localAddress": "192.0.2.21",
            "remoteAddress": "192.0.2.22", "key": 410, "mtu": 1400, "usePmtu": True,
        },
        "tcpForwardReview": {
            "class": "Tunnel", "tunnelType": "tcp-forward", "localAddress": "198.51.100.21",
            "remoteAddress": "198.51.100.22", "key": 0, "mtu": 1450, "usePmtu": False,
        },
    },
}


def inspect_trunk(document: Document) -> None:
    trunk = document.at("/Common/uplink")
    assert isinstance(trunk, onboarding.Trunk)
    assert trunk.lacp_enabled is True and trunk.lacp_mode == DeclaredTrunkMode.ACTIVE
    assert trunk.interfaces is not None
    assert all(isinstance(interface, DeviceLink) for interface in trunk.interfaces)
    # An interface is always on the device, so each entry is a reference.
    interfaces = tuple(interface.path for interface in trunk.interfaces)
    assert interfaces == ("1.1", "1.2")
    assert all(interface.kinds == ("net/interface",) for interface in trunk.interfaces)
    native = trunk.object
    assert isinstance(native, net.Trunk) and native.name == "uplink"
    assert native.lacp is True and native.lacp_mode == NativeTrunkMode.ACTIVE
    assert native.distribution_hash == net.TrunkDistributionHash.SRC_DST_IPPORT
    # The native object has links to the same interfaces. They are not loaded.
    links = native.links.interfaces
    assert tuple(link.name for link in links) == ("/Common/1.1", "/Common/1.2")
    assert all(link.reason == "not-loaded" for link in links)
    print(f"Trunk {native.name}: LACP {native.lacp_mode}; declared interfaces {', '.join(interfaces)}")


def inspect_tunnels(document: Document) -> None:
    # Two tunnels with different types have the same class in the declaration.
    overlay = document.at("/Common/overlay")
    transport = document.at("/Common/transport")
    assert isinstance(overlay, onboarding.TunnelVxlan) and isinstance(transport, onboarding.TunnelGre)
    assert overlay.tunnel_type == onboarding.TunnelTunnelType.VXLAN
    assert transport.tunnel_type == onboarding.TunnelTunnelType.GRE
    inspect_tunnel_projection(overlay)
    inspect_tunnel_projection(transport)


def inspect_tunnel_projection(tunnel: onboarding.Tunnel) -> net.TunnelsTunnel:
    native = tunnel.object
    assert isinstance(native, net.TunnelsTunnel)
    assert str(native.local_address) == str(tunnel.local_address)
    assert str(native.remote_address) == str(tunnel.remote_address)
    assert (native.key, native.mtu) == (tunnel.key, tunnel.mtu)
    try:
        # The library does not know which profile the device uses for this type, so the property
        # gives an error.
        _ = native.profile
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"{tunnel.tunnel_type}: {native.local_address} to {native.remote_address}; "
              f"key {native.key}, MTU {native.mtu}; profile {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit the tunnel profile")
    return native


def inspect_geneve(document: Document) -> None:
    geneve = document.at("/Common/geneveReview")
    assert isinstance(geneve, onboarding.TunnelGeneve)
    assert geneve.tunnel_type == onboarding.TunnelTunnelType.GENEVE
    # With this option, the device finds the largest packet that the path permits.
    native = inspect_tunnel_projection(geneve)
    assert native.use_pmtu == geneve.use_pmtu is True
    print(f"GENEVE path MTU discovery: {geneve.use_pmtu}")


def inspect_tcp_forward(document: Document) -> None:
    forward = document.at("/Common/tcpForwardReview")
    assert isinstance(forward, onboarding.TunnelTcpForward)
    assert forward.tunnel_type == onboarding.TunnelTunnelType.TCP_FORWARD
    native = inspect_tunnel_projection(forward)
    assert native.use_pmtu == forward.use_pmtu is False
    print(f"TCP-forward path MTU discovery: {forward.use_pmtu}")


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--additional-tunnels", action="store_true", help="read the GENEVE and TCP-forward examples")
    arguments = parser.parse_args()
    # Read one of the declarations and check it against the schema. This connects to no device.
    document = onboarding.parse(ADDITIONAL_TUNNELS if arguments.additional_tunnels else DECLARATION)
    assert not document.findings
    if arguments.additional_tunnels:
        inspect_geneve(document)
        inspect_tcp_forward(document)
    else:
        inspect_trunk(document)
        inspect_tunnels(document)
