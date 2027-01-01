# SPDX-License-Identifier: MIT

"""Inspect declared and named AS3 source translation settings."""

from bigip_control.document import DeviceLink, Document, as3

APPLICATION = "/edge/web"
DECLARATION = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "edge": {
        "class": "Tenant",
        "web": {
            "class": "Application",
            "localService": {
                "class": "Service_HTTP",
                "virtualAddresses": ["192.0.2.80"],
                "snat": {"use": "outbound"},
            },
            "existingService": {
                "class": "Service_HTTP",
                "virtualAddresses": ["192.0.2.81"],
                "snat": {"bigip": "/Common/approved-snat"},
            },
            "outbound": {"class": "SNAT_Pool", "snatAddresses": ["192.0.2.40", "192.0.2.41"]},
            "reserved": {
                "class": "SNAT_Translation",
                "address": "192.0.2.42",
                "arpEnabled": True,
                "maxConnections": 100,
            },
        },
    },
}


def read_pool_references(document: Document) -> None:
    local = document.at(f"{APPLICATION}/localService")
    existing = document.at(f"{APPLICATION}/existingService")
    assert isinstance(local, as3.ServiceHttp) and isinstance(existing, as3.ServiceHttp)
    # This service uses a pool from the same declaration. The library gives the pool itself.
    pool = local.snat
    assert isinstance(pool, as3.SnatPool)
    assert pool.snat_addresses is not None
    addresses = tuple(str(address) for address in pool.snat_addresses)
    assert addresses == ("192.0.2.40", "192.0.2.41")
    # Go in the other direction, from the pool to the places that use it.
    (reference,) = pool.node.used_by
    assert reference.path == f"{APPLICATION}/localService/snat/use"
    print(f"Declared pool {pool.node.path}: {', '.join(addresses)}")
    # This service uses a pool that is already on the device, so the library gives a reference.
    link = existing.snat
    assert isinstance(link, DeviceLink)
    assert link.path == "/Common/approved-snat" and link.kinds == ("ltm/snatpool",)
    print(f"Existing pool reference: {link.path}")


def read_translation(document: Document) -> None:
    # A translation address can have its own limit of connections.
    translation = document.at(f"{APPLICATION}/reserved")
    assert isinstance(translation, as3.SnatTranslation)
    assert str(translation.address) == "192.0.2.42"
    assert translation.arp_enabled is True and translation.max_connections == 100
    print(
        f"Declared translation: {translation.address}; ARP {translation.arp_enabled}; "
        f"connection limit {translation.max_connections}"
    )


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    read_pool_references(document)
    read_translation(document)
