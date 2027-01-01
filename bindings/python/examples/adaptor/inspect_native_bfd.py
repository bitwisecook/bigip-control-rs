# SPDX-License-Identifier: MIT

"""Inspect saved BFD settings and the route-domain link in a local archive."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import net

CONFIGURATION = """
net route-domain /Common/reviewRoutingDomain {
    id 45
}
net routing bfd /Common/reviewBfd {
    slow-timer 1500
    route-domain /Common/reviewRoutingDomain
    vlan {
        /Common/reviewFollowing {
            interval 300
            minrx 250
            multiplier 3
        }
    }
    multihop-peer {
        192.0.2.52 {
            interval 500
            minrx 400
            multiplier 5
        }
    }
}
"""



def inspect_bfd(device: Device) -> None:
    # BFD finds a failed path between two routers. Load its configuration.
    key = device.key(net.RoutingBfd, "/Common/reviewBfd")
    view = device.load(keys=[key])
    bfd = view.get(key)
    assert isinstance(bfd, net.RoutingBfd) and bfd.slow_timer == 1500
    assert list(bfd.vlan) == ["/Common/reviewFollowing"]
    assert list(bfd.multihop_peer) == ["192.0.2.52"]
    print(f"Saved BFD: slow timer {bfd.slow_timer}, one VLAN and one multihop peer")


def inspect_vlan_settings(device: Device) -> None:
    key = device.key(net.RoutingBfd, "/Common/reviewBfd")
    view = device.load(keys=[key])
    bfd = view.get(key)
    # A VLAN entry has the times for the neighbours on that VLAN. They are texts, because BIG-IP
    # also permits a word here.
    vlan = bfd.vlan["/Common/reviewFollowing"]
    assert isinstance(vlan, net.RoutingBfdVlan)
    assert (vlan.interval, vlan.minrx, vlan.multiplier) == ("300", "250", "3")
    print(f"Saved VLAN: interval {vlan.interval!r}, minimum receive {vlan.minrx!r}, multiplier {vlan.multiplier!r}")


def inspect_peer_settings(device: Device) -> None:
    key = device.key(net.RoutingBfd, "/Common/reviewBfd")
    view = device.load(keys=[key])
    bfd = view.get(key)
    # A multihop peer is more than one router away, so it has its own times.
    peer = bfd.multihop_peer["192.0.2.52"]
    assert isinstance(peer, net.RoutingBfdMultihopPeer)
    assert (peer.interval, peer.minrx, peer.multiplier) == ("500", "400", "5")
    print(f"Saved peer: interval {peer.interval!r}, minimum receive {peer.minrx!r}, multiplier {peer.multiplier!r}")


def inspect_route_domain(device: Device) -> None:
    key = device.key(net.RoutingBfd, "/Common/reviewBfd")
    view = device.load(keys=[key])
    bfd = view.get(key)
    # The object belongs to one route domain. Follow the link to read the ID.
    bfd_links = bfd.links
    route_link = bfd_links.route_domain
    assert route_link.name == "/Common/reviewRoutingDomain" and route_link.reason == "not-loaded"
    followed_view = device.load(keys=[key], follow=["route-domain"])
    followed_bfd = followed_view.get(key)
    result = followed_bfd.links.route_domain
    route_domain = result.get()
    assert isinstance(route_domain, net.RouteDomain) and route_domain.id == 45
    print(f"Saved route domain {route_link.name}: {route_link.reason} before follow, ID {route_domain.id}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "bfd.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_bfd(device)
            inspect_vlan_settings(device)
            inspect_peer_settings(device)
            inspect_route_domain(device)
