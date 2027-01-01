# SPDX-License-Identifier: MIT

"""Follow named AS3 address discovery from pool members."""

from bigip_control.document import Document, as3

PATH = "/Example/App"
SAMPLE = {
    "class": "ADC", "schemaVersion": "3.50.0",
    "Example": {
        "class": "Tenant",
        "App": {
            "class": "Application",
            "fixed": {
                "class": "Address_Discovery", "addressDiscovery": "static",
                "servers": [{"name": "worker-a", "address": "192.0.2.10"}],
            },
            "byName": {
                "class": "Address_Discovery", "addressDiscovery": "fqdn",
                "hostname": "pool.example.test", "addressFamily": "IPv4",
                "autoPopulate": True, "updateInterval": 30,
            },
            "backend": {
                "class": "Pool",
                "members": [
                    {"servicePort": 443, "addressDiscovery": {"use": "fixed"}},
                    {"servicePort": 8443, "addressDiscovery": {"use": "byName"}},
                ],
            },
        },
    },
}


def inspect_fixed(fixed: as3.AddressDiscoveryStatic) -> None:
    assert fixed.address_discovery == as3.AddressDiscoveryAddressDiscovery.STATIC
    assert not fixed.share_nodes and fixed.server_addresses is None and fixed.servers is not None
    # This discovery has a fixed list. Each server has a name and an address.
    (server,) = fixed.servers
    assert isinstance(server, as3.AddressDiscoveryStaticServers)
    assert server.name == "worker-a" and str(server.address) == "192.0.2.10"
    print(f"Static server: {server.name} {server.address}")


def inspect_name(by_name: as3.AddressDiscoveryFqdn) -> None:
    assert by_name.address_discovery == as3.AddressDiscoveryAddressDiscovery.FQDN
    assert by_name.address_family == as3.AddressDiscoveryFqdnAddressFamily.IPV4
    # The device asks for the DNS name each 30 seconds. It adds each address of the answer to the
    # pool.
    assert by_name.auto_populate and by_name.update_interval == 30
    print(f"FQDN: {by_name.hostname}, {by_name.address_family}, auto populate, {by_name.update_interval} s update")


def read_discovery(document: Document) -> tuple[as3.AddressDiscoveryStatic, as3.AddressDiscoveryFqdn]:
    pool = document.at(f"{PATH}/backend")
    assert isinstance(pool, as3.Pool) and pool.members is not None
    # Each member refers to a discovery by its name. Follow the two references.
    fixed_member, named_member = pool.members
    assert isinstance(fixed_member, as3.PoolMemberStatic)
    assert isinstance(named_member, as3.PoolMemberStatic)
    assert (fixed_member.service_port, named_member.service_port) == (443, 8443)
    fixed, by_name = fixed_member.address_discovery, named_member.address_discovery
    assert isinstance(fixed, as3.AddressDiscoveryStatic)
    assert isinstance(by_name, as3.AddressDiscoveryFqdn)
    print(
        f"Discovery modes at ports {fixed_member.service_port} and {named_member.service_port}: "
        f"{fixed.address_discovery}, {by_name.address_discovery}"
    )
    return fixed, by_name


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(SAMPLE, as3.Adc)
    assert not document.findings
    fixed, by_name = read_discovery(document)
    inspect_fixed(fixed)
    inspect_name(by_name)
