# SPDX-License-Identifier: MIT

"""Compare saved GENEVE, GRE and IP-in-IP profiles with their parents."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import net

CONFIGURATION = """
net tunnels geneve /Common/geneve-parent {
    port 6081
    flooding-type multicast
}
net tunnels geneve /Common/geneve-review {
    defaults-from /Common/geneve-parent
    port 6082
    flooding-type multipoint
}
net tunnels gre /Common/gre-parent {
    encapsulation standard
    rx-csum disabled
    tx-csum disabled
}
net tunnels gre /Common/gre-review {
    defaults-from /Common/gre-parent
    encapsulation transparent-ethernet-bridging
    rx-csum enabled
    tx-csum enabled
}
net tunnels ipip /Common/ipip-parent {
    proto IPv4
    ds-lite disabled
}
net tunnels ipip /Common/ipip-review {
    defaults-from /Common/ipip-parent
    proto IPv6
    ds-lite enabled
}
"""


def inspect_geneve(device: Device) -> None:
    key = device.key(net.TunnelsGeneve, "/Common/geneve-review")
    geneve = device.load(keys=[key]).get(key)
    assert isinstance(geneve, net.TunnelsGeneve)
    assert geneve.port == 6082 and geneve.flooding_type == net.TunnelsGeneveFloodingType.MULTIPOINT
    geneve_links = geneve.links
    assert isinstance(geneve_links, net.TunnelsGeneveLinks)
    # Each profile names its parent. Load again with the link to compare the values.
    named = geneve_links.defaults_from
    assert named.name == "/Common/geneve-parent" and named.reason == "not-loaded"
    followed_geneve = device.load(keys=[key], follow=["defaults-from"]).get(key)
    assert isinstance(followed_geneve, net.TunnelsGeneve)
    parent = followed_geneve.defaults_from
    assert isinstance(parent, net.TunnelsGeneve) and parent.name == named.name
    assert parent.port == 6081 and parent.flooding_type == net.TunnelsGeneveFloodingType.MULTICAST
    print(f"GENEVE: child {geneve.port}/{geneve.flooding_type}; parent {parent.port}/{parent.flooding_type}")


def inspect_gre(device: Device) -> None:
    key = device.key(net.TunnelsGre, "/Common/gre-review")
    gre = device.load(keys=[key]).get(key)
    assert isinstance(gre, net.TunnelsGre)
    assert gre.encapsulation == net.TunnelsGreEncapsulation.TRANSPARENT_ETHERNET_BRIDGING
    assert gre.rx_csum is True and gre.tx_csum is True
    gre_links = gre.links
    assert isinstance(gre_links, net.TunnelsGreLinks)
    # A GRE profile sets what goes into the tunnel, and if the packets have checksums.
    named = gre_links.defaults_from
    assert named.name == "/Common/gre-parent" and named.reason == "not-loaded"
    followed_gre = device.load(keys=[key], follow=["defaults-from"]).get(key)
    assert isinstance(followed_gre, net.TunnelsGre)
    parent = followed_gre.defaults_from
    assert isinstance(parent, net.TunnelsGre) and parent.name == named.name
    assert parent.encapsulation == net.TunnelsGreEncapsulation.STANDARD
    assert parent.rx_csum is False and parent.tx_csum is False
    print(f"GRE: child {gre.encapsulation}, checksums {gre.rx_csum}/{gre.tx_csum}; "
          f"parent {parent.encapsulation}, checksums {parent.rx_csum}/{parent.tx_csum}")


def inspect_ipip(device: Device) -> None:
    key = device.key(net.TunnelsIpip, "/Common/ipip-review")
    ipip = device.load(keys=[key]).get(key)
    assert isinstance(ipip, net.TunnelsIpip)
    assert ipip.proto == net.TunnelsIpipProto.IPV6 and ipip.ds_lite == net.TunnelsIpipDsLite.ENABLED
    ipip_links = ipip.links
    assert isinstance(ipip_links, net.TunnelsIpipLinks)
    # An IP-in-IP profile sets the inner protocol. DS-Lite sends IPv4 through an IPv6 network.
    named = ipip_links.defaults_from
    assert named.name == "/Common/ipip-parent" and named.reason == "not-loaded"
    followed_ipip = device.load(keys=[key], follow=["defaults-from"]).get(key)
    assert isinstance(followed_ipip, net.TunnelsIpip)
    parent = followed_ipip.defaults_from
    assert isinstance(parent, net.TunnelsIpip) and parent.name == named.name
    assert parent.proto == net.TunnelsIpipProto.IPV4 and parent.ds_lite == net.TunnelsIpipDsLite.DISABLED
    print(f"IP-in-IP: child {ipip.proto}, DS-Lite {ipip.ds_lite}; parent {parent.proto}, DS-Lite {parent.ds_lite}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "profiles.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_geneve(device)
            inspect_gre(device)
            inspect_ipip(device)
