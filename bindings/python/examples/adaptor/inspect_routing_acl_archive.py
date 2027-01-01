# SPDX-License-Identifier: MIT

"""Inspect saved routing ACL entries and their route-domain link."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.errors import NotLoadedError
from bigip_control.model import net

CONFIGURATION = """
net route-domain /Common/reviewAclDomain {
    id 45
}
net routing access-list /Common/review-acl {
    description "Synthetic archive rules"
    route-domain /Common/reviewAclDomain
    entries {
        10 {
            action permit
            source 192.0.2.0/24
            destination 198.51.100.0/24
            exact-match enabled
        }
        20 {
            action deny
            source 192.0.2.10
            destination 198.51.100.20
            exact-match disabled
        }
        30 {
            action permit
            source 192.0.2.10/32
            destination 2001:db8::8/128
            exact-match enabled
        }
    }
}
"""


def read_prefix_entry(entry: net.RoutingAccessListEntry, sequence: str) -> None:
    assert isinstance(entry, net.RoutingAccessListEntry)
    assert (entry.action, entry.exact_match) == ("permit", True)
    # The library cannot parse the prefix of these entries. The state is "opaque", and a typed
    # read gives an error and not a wrong address.
    for field in ("source", "destination"):
        state = entry.field_state(field)
        assert state.state == "opaque" and state.value is None
        try:
            getattr(entry, field)
        except NotLoadedError as error:
            assert error.code == "bigip.view.not-loaded"
        else:
            raise AssertionError(f"Expected the typed {field} getter to refuse the opaque field")
    print(f"Prefix entry {sequence}: {entry.action}, exact {entry.exact_match}, both address fields opaque")


def read_saved_entries(device: Device) -> None:
    # An access list of the routing process has numbered entries, each with an action.
    key = device.key(net.RoutingAccessList, "/Common/review-acl")
    view = device.load(keys=[key])
    acl = view.get(key)
    assert isinstance(acl, net.RoutingAccessList) and acl.description == "Synthetic archive rules"
    assert set(acl.entries) == {"10", "20", "30"}
    read_prefix_entry(acl.entries["10"], "10")
    # This entry names two hosts, so the library gives their addresses.
    host = acl.entries["20"]
    assert isinstance(host, net.RoutingAccessListEntry)
    assert (str(host.source), str(host.destination)) == ("192.0.2.10", "198.51.100.20")
    assert (host.action, host.exact_match) == ("deny", False)
    print(f"Host entry 20: {host.source} to {host.destination}, {host.action}, exact {host.exact_match}")
    read_prefix_entry(acl.entries["30"], "30")


def read_route_domain(device: Device) -> None:
    key = device.key(net.RoutingAccessList, "/Common/review-acl")
    view = device.load(keys=[key])
    acl = view.get(key)
    links = acl.links
    assert isinstance(links, net.RoutingAccessListLinks)
    # The list belongs to one route domain. Load again and follow the link to read it.
    configured = links.route_domain
    assert configured.name == "/Common/reviewAclDomain" and configured.reason == "not-loaded"
    followed_view = device.load(keys=[key], follow=["route-domain"])
    followed_acl = followed_view.get(key)
    result = followed_acl.links.route_domain
    domain = result.get()
    assert isinstance(domain, net.RouteDomain) and domain.id == 45
    print(f"Route domain {configured.name}: {configured.reason} before follow, ID {domain.id}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "routing-acl.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            read_saved_entries(device)
            read_route_domain(device)
