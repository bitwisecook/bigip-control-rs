# SPDX-License-Identifier: MIT

"""Read TCP and UDP template inputs with different backend member forms."""

from bigip_control.document import DeviceLink, fast

TCP = {
    "name": "bigip-fast-templates/tcp",
    "parameters": {
        "tenant_name": "Example", "app_name": "streams", "virtual_address": "192.0.2.1",
        "pool_members": [{"serverAddresses": ["198.51.100.1", "198.51.100.2"], "servicePort": 8443}],
    },
}
UDP = {
    "name": "bigip-fast-templates/udp",
    "parameters": {
        "tenant_name": "Example", "app_name": "datagrams", "virtual_address": "192.0.2.2",
        "use_existing_nodes": True,
        "existing_pool_members": [{"serverAddresses": "/Common/datagram-a", "servicePort": 5353}],
    },
}


def read_tcp_member(parameters: fast.TcpParameters) -> str:
    assert parameters.pool_members is not None
    # This member has two addresses and one port.
    (tcp_member,) = parameters.pool_members
    assert isinstance(tcp_member, fast.TcpParametersPoolMembers)
    addresses = tuple(map(str, tcp_member.server_addresses))
    assert addresses == ("198.51.100.1", "198.51.100.2") and tcp_member.service_port == 8443
    return f"{', '.join(addresses)}; member port {tcp_member.service_port}"


def read_tcp() -> None:
    # Read the parameters of the TCP template. The result has the class for that template.
    document = fast.parse(TCP)
    assert not document.findings
    definition = document.root
    assert isinstance(definition, fast.FastApplicationDefinitionBigipFastTemplatesTcp)
    tcp = definition.parameters
    assert isinstance(tcp, fast.TcpParameters)
    assert (str(tcp.virtual_address), tcp.virtual_port) == ("192.0.2.1", 443)
    assert tcp.use_static_members and not tcp.use_existing_nodes
    print(f"TCP listener {tcp.virtual_address}:{tcp.virtual_port}; addresses {read_tcp_member(tcp)}")


def read_udp_member(parameters: fast.UdpParameters) -> str:
    assert parameters.existing_pool_members is not None
    (udp_member,) = parameters.existing_pool_members
    assert isinstance(udp_member, fast.UdpParametersExistingPoolMembers)
    # This member refers to a node that is already on the device.
    node = udp_member.server_addresses
    assert isinstance(node, DeviceLink)
    assert node.path == "/Common/datagram-a" and node.kinds == ("ltm/node",)
    assert udp_member.service_port == 5353
    return f"{node.path}; member port {udp_member.service_port}"


def read_udp() -> None:
    # Read the parameters of the UDP template. Its class has the same form of names.
    document = fast.parse(UDP)
    assert not document.findings
    definition = document.root
    assert isinstance(definition, fast.FastApplicationDefinitionBigipFastTemplatesUdp)
    udp = definition.parameters
    assert isinstance(udp, fast.UdpParameters)
    assert (str(udp.virtual_address), udp.virtual_port) == ("192.0.2.2", 4433)
    assert udp.use_existing_nodes and udp.pool_members is None
    print(f"UDP listener {udp.virtual_address}:{udp.virtual_port}; node {read_udp_member(udp)}")


if __name__ == "__main__":
    read_tcp()
    read_udp()
