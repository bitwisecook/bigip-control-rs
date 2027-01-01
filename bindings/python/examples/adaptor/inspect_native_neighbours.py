# SPDX-License-Identifier: MIT

"""Inspect saved neighbour mappings and router advertisement settings."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import net

CONFIGURATION = """
net arp /Common/reviewNeighbourV4 {
    ip-address 192.0.2.31
    mac-address 02:00:5e:10:00:31
}
net ndp /Common/reviewNeighbourV6 {
    ip-address 2001:db8:20::31
    mac-address 02:00:5e:10:00:32
}
net router-advertisement /Common/reviewRouterAdvertisement {
    current-hop-limit 64
    min-interval 30
    max-interval 90
    prefixes {
        reviewLocalRange {
            prefix 2001:db8:20::
            prefix-length 64
            preferred-lifetime 1800
            valid-lifetime 3600
        }
    }
}
"""



def inspect_arp(device: Device) -> None:
    # A static ARP entry gives the MAC address for an IPv4 address.
    key = device.key(net.Arp, "/Common/reviewNeighbourV4")
    view = device.load(keys=[key])
    arp = view.get(key)
    assert isinstance(arp, net.Arp)
    assert str(arp.ip_address) == "192.0.2.31"
    assert arp.mac_address == "02:00:5e:10:00:31"
    print(f"Saved ARP mapping: {arp.ip_address} to {arp.mac_address}")


def inspect_ndp(device: Device) -> None:
    # A static NDP entry does the same for an IPv6 address.
    key = device.key(net.Ndp, "/Common/reviewNeighbourV6")
    view = device.load(keys=[key])
    ndp = view.get(key)
    assert isinstance(ndp, net.Ndp)
    assert str(ndp.ip_address) == "2001:db8:20::31"
    assert ndp.mac_address == "02:00:5e:10:00:32"
    print(f"Saved NDP mapping: {ndp.ip_address} to {ndp.mac_address}")


def inspect_advertisement(device: Device) -> None:
    # The device sends router advertisements to the hosts on a VLAN, at an interval between these
    # two values.
    key = device.key(net.RouterAdvertisement, "/Common/reviewRouterAdvertisement")
    view = device.load(keys=[key])
    advertisement = view.get(key)
    assert isinstance(advertisement, net.RouterAdvertisement)
    assert (advertisement.current_hop_limit, advertisement.min_interval, advertisement.max_interval) == (64, 30, 90)
    print(
        f"Saved router advertisement: hop limit {advertisement.current_hop_limit}, "
        f"interval bounds {advertisement.min_interval} to {advertisement.max_interval}"
    )


def inspect_advertised_prefix(device: Device) -> None:
    key = device.key(net.RouterAdvertisement, "/Common/reviewRouterAdvertisement")
    view = device.load(keys=[key])
    advertisement = view.get(key)
    # A host makes its own address from the prefix. The two lifetimes tell for how long it can use
    # that address.
    prefix = advertisement.prefixes["reviewLocalRange"]
    assert isinstance(prefix, net.RouterAdvertisementPrefix)
    assert str(prefix.prefix) == "2001:db8:20::" and prefix.prefix_length == 64
    assert (prefix.preferred_lifetime, prefix.valid_lifetime) == (1800, 3600)
    print(
        f"Saved prefix: {prefix.prefix}/{prefix.prefix_length}, "
        f"preferred lifetime {prefix.preferred_lifetime}, valid lifetime {prefix.valid_lifetime}"
    )


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "neighbours.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_arp(device)
            inspect_ndp(device)
            inspect_advertisement(device)
            inspect_advertised_prefix(device)
