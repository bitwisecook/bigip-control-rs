# SPDX-License-Identifier: MIT

"""Inspect two declared transport services and their shared AS3 address."""

from bigip_control.document import DeviceLink, Document, as3

APPLICATION = "/edge/dns"
DECLARATION = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "edge": {
        "class": "Tenant",
        "dns": {
            "class": "Application",
            "address": {"class": "Service_Address", "virtualAddress": "192.0.2.53"},
            "tcpService": {
                "class": "Service_TCP",
                "virtualAddresses": [{"use": "address"}],
                "virtualPort": 53,
                "profileTCP": {
                    "ingress": {"use": "ingressTcp"},
                    "egress": {"bigip": "/Common/tcp"},
                },
                "pool": "backends",
            },
            "udpService": {
                "class": "Service_UDP",
                "virtualAddresses": [{"use": "address"}],
                "virtualPort": 53,
                "profileUDP": {"use": "datagram"},
                "pool": "backends",
            },
            "ingressTcp": {"class": "TCP_Profile", "nagle": "auto", "delayedAcks": False},
            "datagram": {"class": "UDP_Profile", "idleTimeout": 45, "datagramLoadBalancing": True},
            "backends": {
                "class": "Pool",
                "members": [{"servicePort": 53, "serverAddresses": ["192.0.2.54"]}],
            },
        },
    },
}


def read_services(document: Document) -> tuple[as3.ServiceTcp, as3.ServiceUdp]:
    # DNS uses UDP, and TCP for a large answer. Each service has its own class.
    tcp = document.at(f"{APPLICATION}/tcpService")
    udp = document.at(f"{APPLICATION}/udpService")
    assert isinstance(tcp, as3.ServiceTcp) and isinstance(udp, as3.ServiceUdp)
    assert (tcp.layer4, tcp.virtual_port) == ("tcp", 53)
    assert (udp.layer4, udp.virtual_port) == ("udp", 53)
    print(f"Declared services: {tcp.layer4}:{tcp.virtual_port} and {udp.layer4}:{udp.virtual_port}")
    return tcp, udp


def read_address(document: Document, tcp: as3.ServiceTcp, udp: as3.ServiceUdp) -> None:
    # The two services share one address object. Its node gives the two places that use it.
    address = document.at(f"{APPLICATION}/address")
    assert isinstance(address, as3.ServiceAddress)
    assert str(address.virtual_address) == "192.0.2.53"
    assert tcp.virtual_addresses == (address,) and udp.virtual_addresses == (address,)
    paths = sorted(reference.path for reference in address.node.used_by)
    assert paths == [
        f"{APPLICATION}/tcpService/virtualAddresses/0/use",
        f"{APPLICATION}/udpService/virtualAddresses/0/use",
    ]
    print(f"Shared declared address: {address.virtual_address}; {len(paths)} references")


def read_tcp_profiles(tcp: as3.ServiceTcp) -> None:
    profiles = tcp.profile_tcp
    assert isinstance(profiles, as3.ServiceTcpProfileTcp)
    # A TCP service can have another profile for each side. The profile for the server side is on
    # the device.
    ingress = profiles.ingress
    egress = profiles.egress
    assert isinstance(ingress, as3.TcpProfile)
    assert ingress.nagle == as3.TcpProfileNagle.AUTO and ingress.delayed_acks is False
    assert isinstance(egress, DeviceLink) and egress.path == "/Common/tcp"
    print(f"TCP ingress: {ingress.node.path}, Nagle {ingress.nagle}; existing egress: {egress.path}")


def read_udp_profile(udp: as3.ServiceUdp) -> None:
    # With this option, the device selects a pool member for each datagram.
    profile = udp.profile_udp
    assert isinstance(profile, as3.UdpProfile)
    assert profile.idle_timeout == 45 and profile.datagram_load_balancing is True
    print(f"UDP profile: {profile.node.path}, idle timeout {profile.idle_timeout} s; datagram balancing enabled")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    tcp, udp = read_services(document)
    read_address(document, tcp, udp)
    read_tcp_profiles(tcp)
    read_udp_profile(udp)
