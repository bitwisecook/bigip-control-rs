# SPDX-License-Identifier: MIT

"""Inspect saved routing filter entries and their typed field evidence."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.errors import NotLoadedError
from bigip_control.model import net

CONFIGURATION = """
net routing prefix-list /Common/reviewPrefixList {
    entries {
        10 {
            action permit
            prefix 192.0.2.0/24
            prefix-len-range 24-28
        }
        20 {
            action deny
            prefix 198.51.100.0
            prefix-len-range 24-32
        }
    }
}
net routing community-list /Common/reviewCommunityList {
    type expanded
    entries {
        10 {
            action permit
            regex "^64512:100$"
        }
        20 {
            action deny
            regex "^64512:200$"
        }
    }
}
"""


def inspect_prefix_list(device: Device) -> None:
    # A prefix list permits or denies routes by their network. The entries have numbers as names.
    key = device.key(net.RoutingPrefixList, "/Common/reviewPrefixList")
    view = device.load(keys=[key])
    owner = view.get(key)
    assert isinstance(owner, net.RoutingPrefixList) and set(owner.entries) == {"10", "20"}
    print(f"Saved prefix list {owner.name}: entries {', '.join(sorted(owner.entries))}")


def inspect_prefix_fields(device: Device) -> None:
    key = device.key(net.RoutingPrefixList, "/Common/reviewPrefixList")
    view = device.load(keys=[key])
    owner = view.get(key)
    # The library cannot parse the prefix of this entry. The field is "opaque", and a typed read
    # gives an error.
    cidr = owner.entries["10"]
    assert isinstance(cidr, net.RoutingPrefixListEntry)
    assert (cidr.action, cidr.prefix_len_range) == ("permit", "24-28")
    state = cidr.field_state("prefix")
    assert state.state == "opaque" and state.value is None
    try:
        _ = cidr.prefix
    except NotLoadedError as error:
        assert error.code == "bigip.view.not-loaded"
        print(f"Prefix entry 10: {cidr.action}, range {cidr.prefix_len_range}, {state.state}, {error.code}")
    else:
        raise AssertionError("Expected the typed prefix getter to refuse the opaque field")

    # The prefix of this entry is an address, so the property gives it with its type.
    bare = owner.entries["20"]
    assert isinstance(bare, net.RoutingPrefixListEntry)
    assert str(bare.prefix) == "198.51.100.0" and bare.prefix_len_range == "24-32"
    print(f"Prefix entry 20: typed address {bare.prefix}, range {bare.prefix_len_range}")


def inspect_community_list(device: Device) -> None:
    # A community list does the same with the communities of a BGP route. The type "expanded" uses
    # regular expressions.
    key = device.key(net.RoutingCommunityList, "/Common/reviewCommunityList")
    view = device.load(keys=[key])
    policy = view.get(key)
    assert isinstance(policy, net.RoutingCommunityList)
    assert policy.type is net.RoutingCommunityListType.EXPANDED
    assert set(policy.entries) == {"10", "20"}
    print(f"Saved community list {policy.name}: {policy.type}, entries {', '.join(sorted(policy.entries))}")


def inspect_community_fields(device: Device) -> None:
    key = device.key(net.RoutingCommunityList, "/Common/reviewCommunityList")
    view = device.load(keys=[key])
    policy = view.get(key)
    # Each entry has an action and a regular expression.
    permit = policy.entries["10"]
    deny = policy.entries["20"]
    assert isinstance(permit, net.RoutingCommunityListEntry)
    assert isinstance(deny, net.RoutingCommunityListEntry)
    assert (permit.action, permit.regex) == ("permit", "^64512:100$")
    assert (deny.action, deny.regex) == ("deny", "^64512:200$")
    print(f"Community entry 10: {permit.action} {permit.regex}; entry 20: {deny.action} {deny.regex}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "route-filters.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_prefix_list(device)
            inspect_prefix_fields(device)
            inspect_community_list(device)
            inspect_community_fields(device)
