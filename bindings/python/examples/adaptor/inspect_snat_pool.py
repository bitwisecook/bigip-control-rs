# SPDX-License-Identifier: MIT

"""Inspect a saved SNAT rule, pool and translation addresses."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm snat /Common/checkout-snat {
    snatpool /Common/checkout-egress
    source-port preserve
}
ltm snatpool /Common/checkout-egress {
    members { /Common/192.0.2.40 /Common/192.0.2.41 }
}
ltm snat-translation /Common/192.0.2.40 {
    address 192.0.2.40
    traffic-group /Common/checkout-traffic
}
ltm snat-translation /Common/192.0.2.41 {
    address 192.0.2.41
    traffic-group /Common/checkout-traffic
}
"""


def inspect_snat(device: Device) -> str:
    name = "/Common/checkout-snat"
    # A SNAT changes the source address of a connection. This one takes the address from a pool.
    view = device.load(ltm.Snat, name)
    snat = view.get(ltm.Snat, name)
    assert snat is not None and snat.source_port == ltm.SnatSourcePort.PRESERVE
    links: ltm.SnatLinks = snat.links
    pool_reference = links.snatpool
    assert pool_reference.name == "/Common/checkout-egress"
    assert pool_reference.reason == "not-loaded"
    print(f"SNAT pool reference: {pool_reference.name}; source port {snat.source_port}")
    return pool_reference.name


def inspect_pool(device: Device, pool_name: str) -> ltm.Snatpool:
    # Load the pool without its members. The names are there, but not the addresses.
    view = device.load(ltm.Snatpool, pool_name)
    shallow = view.get(ltm.Snatpool, pool_name)
    assert shallow is not None
    links: ltm.SnatpoolLinks = shallow.links
    assert shallow.members.names == ("/Common/192.0.2.40", "/Common/192.0.2.41")
    assert all(member.reason == "not-loaded" for member in links.members)
    print(f"Saved translation names: {', '.join(shallow.members.names)}")

    # Follow the links to the translation addresses.
    view = device.load(ltm.Snatpool, pool_name, follow=["members"])
    pool = view.get(ltm.Snatpool, pool_name)
    assert pool is not None and pool.members.names == shallow.members.names
    assert all(member.reason is None for member in pool.links.members)
    return pool


def inspect_translations(pool: ltm.Snatpool) -> None:
    translations: list[str] = []
    for member in pool.members:
        assert isinstance(member, ltm.SnatTranslation)
        assert member.address is not None
        links: ltm.SnatTranslationLinks = member.links
        # Each address belongs to a traffic group, so it moves to the other device at a failover.
        group = links.traffic_group
        assert group.name == "/Common/checkout-traffic" and group.reason == "not-loaded"
        translations.append(str(member.address))
    assert translations == ["192.0.2.40", "192.0.2.41"]
    print(f"Loaded translation addresses: {', '.join(translations)}")
    print("Configured traffic group: /Common/checkout-traffic not-loaded")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "snat.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            pool_name = inspect_snat(device)
            pool = inspect_pool(device, pool_name)
            inspect_translations(pool)
