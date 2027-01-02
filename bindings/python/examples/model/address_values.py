# SPDX-License-Identifier: MIT

"""Inspect BIG-IP address and endpoint values without reading a device."""

from ipaddress import ip_address

from bigip_control import Endpoint
from bigip_control.model.addresses import (
    Address,
    Destination,
    IPv4Destination,
    IPv6Destination,
    Network,
    PlainAddress,
    Port,
    ProbeTarget,
    ScopedIPv4Address,
    ScopedIPv6Address,
    destination,
    parse_address,
    scoped_address,
)


def read_endpoint():
    # BIG-IP writes an address with its folder, its route domain and its port. "any" and 0 are the
    # same port.
    listener = Endpoint.parse("/Common/App/[2001:db8::10%0]:any")
    assert listener.ip == ip_address("2001:db8::10")
    assert listener.partition == "Common" and str(listener.folder) == "/Common/App"
    assert listener.route_domain == 0 and listener.port == 0
    assert listener.port_spelling == "any"
    assert listener.to_wire() == "/Common/App/[2001:db8::10%0]:0"
    assert listener == Endpoint.parse("/Common/App/[2001:db8::10%0]:0")
    # An address with the route domain 0 is not the same text as one without a route domain.
    assert listener != Endpoint.parse("/Common/App/[2001:db8::10]:0")

    # An end point can also have a DNS name.
    backend = Endpoint.parse("backend.example.net:443")
    assert backend.hostname == "backend.example.net" and backend.ip is None
    print(f"Endpoint: {listener.to_wire()}")


def read_scoped_addresses():
    # The same address in two route domains is two addresses.
    local: Address = parse_address("192.0.2.10%5")
    remote = scoped_address("2001:db8::10", route_domain=7)
    assert isinstance(local, ScopedIPv4Address)
    assert isinstance(remote, ScopedIPv6Address)
    assert (local.ip, local.route_domain) == (ip_address("192.0.2.10"), 5)
    assert (remote.ip, remote.route_domain) == (ip_address("2001:db8::10"), 7)
    assert local != parse_address("192.0.2.10")
    assert parse_address("any6").ip.is_unspecified
    print(f"Scoped addresses: {local}, {remote}")


def read_destinations():
    # Make a destination from its parts. The type of the address selects the class.
    secure = Port(443)
    assert not secure.is_any
    assert Port(0).is_any
    left = destination("192.0.2.10", secure, route_domain=5)
    right: Destination = destination("2001:db8::10", secure, route_domain=7)
    assert isinstance(left, IPv4Destination)
    assert isinstance(right, IPv6Destination)
    assert left.port == right.port == secure
    assert right.ip == ip_address("2001:db8::10")
    print(f"Destinations: {left}, {right}")


def read_network():
    # The address of a host in a network keeps its host part, and `network` gives the network.
    source = Network.parse("192.0.2.10%5/24")
    assert source.address.ip == ip_address("192.0.2.10")
    assert "192.0.2.0/24" == str(source.network)
    candidate: PlainAddress = ip_address("192.0.2.11")
    assert candidate in source
    assert parse_address("192.0.2.11%6") in source
    # BIG-IP keeps these two as different entries, so they are not equal.
    assert Network.parse("192.0.2.10") != Network.parse("192.0.2.10/32")
    print(f"Network: {source}, prefix {source.network}")


def read_probe_targets():
    # A monitor can use its own port and the address of each member. The address is then None.
    own_port = ProbeTarget.parse("*:8080")
    assert own_port == ProbeTarget(port=Port(8080))
    assert own_port.address is None
    # A monitor can also send its probes to one address. IPv6 has a full stop before the port.
    one_host = ProbeTarget.parse("2001:db8::5.443")
    assert one_host.address == parse_address("2001:db8::5") and one_host.port == 443
    # A monitor of the type icmp has no port in its text.
    every_host = ProbeTarget.parse("*")
    assert every_host.bare and every_host.port is None
    print(f"Probe targets: {own_port}, {one_host}, {every_host}")


if __name__ == "__main__":
    read_endpoint()
    read_scoped_addresses()
    read_destinations()
    read_network()
    read_probe_targets()
