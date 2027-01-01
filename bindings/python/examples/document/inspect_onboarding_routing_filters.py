# SPDX-License-Identifier: MIT

"""Read routing filters and compare the local native projections."""

from bigip_control.document import Document, onboarding
from bigip_control.errors import NotLoadedError, UnsupportedError
from bigip_control.model import net

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "reviewPrefixes": {"class": "RoutingAccessList", "remark": "Review prefixes", "entries": [
            {"name": 10, "action": "permit", "exactMatchEnabled": True,
             "source": "192.0.2.0/24", "destination": "198.51.100.0/24"},
        ]},
        "reviewHosts": {"class": "RoutingAccessList", "remark": "Review hosts", "entries": [
            {"name": 10, "action": "permit", "exactMatchEnabled": True,
             "source": "192.0.2.10", "destination": "198.51.100.20"},
        ]},
        "reviewPath": {"class": "RoutingAsPath", "entries": [{"name": 10, "regex": "^64512$"}]},
        "reviewMap": {"class": "RouteMap", "entries": [
            {"name": 10, "action": "permit", "match": {"asPath": "reviewPath"}},
        ]},
    },
}


def inspect_acl_inputs(document: Document) -> tuple[onboarding.RoutingAccessList, onboarding.RoutingAccessList]:
    prefixes = document.at("/Common/reviewPrefixes")
    hosts = document.at("/Common/reviewHosts")
    assert isinstance(prefixes, onboarding.RoutingAccessList)
    assert isinstance(hosts, onboarding.RoutingAccessList)
    assert prefixes.entries is not None
    # An access list has rules for a source and a destination. One list here uses networks, and
    # the other one uses hosts.
    (rule,) = prefixes.entries
    assert isinstance(rule, onboarding.RoutingAccessListEntries)
    assert rule.action == onboarding.RoutingAccessListEntriesAction.PERMIT
    assert rule.exact_match_enabled is True
    assert (str(rule.source), str(rule.destination)) == ("192.0.2.0/24", "198.51.100.0/24")
    print(f"Declared ACL {rule.name}: {rule.source} to {rule.destination}, {rule.action}, exact {rule.exact_match_enabled}")
    return prefixes, hosts


def inspect_acl_projection(prefixes: onboarding.RoutingAccessList, hosts: onboarding.RoutingAccessList) -> None:
    # Show the same lists as native objects.
    native_prefixes = prefixes.object
    native_hosts = hosts.object
    assert isinstance(native_prefixes, net.RoutingAccessList)
    assert isinstance(native_hosts, net.RoutingAccessList)
    assert native_prefixes.description == prefixes.remark == "Review prefixes"
    prefix_entry = native_prefixes.entries["10"]
    host_entry = native_hosts.entries["10"]
    assert isinstance(prefix_entry, net.RoutingAccessListEntry)
    assert isinstance(host_entry, net.RoutingAccessListEntry)
    assert prefix_entry.action == host_entry.action == "permit"
    assert prefix_entry.exact_match is True and host_entry.exact_match is True
    assert (str(host_entry.source), str(host_entry.destination)) == ("192.0.2.10", "198.51.100.20")
    print(f"Projected host ACL: {host_entry.source} to {host_entry.destination}, {host_entry.action}")
    # The library could not parse the networks of this native entry, so a typed read gives an
    # error.
    for getter in (lambda: prefix_entry.source, lambda: prefix_entry.destination):
        try:
            getter()
        except NotLoadedError as error:
            assert error.code == "bigip.view.not-loaded"
        else:
            raise AssertionError("Expected the fixture's projected non-host address to be unread")
    print("Projected prefix ACL: source and destination bigip.view.not-loaded")


def inspect_as_path(document: Document) -> onboarding.RoutingAsPath:
    route = document.at("/Common/reviewMap")
    assert isinstance(route, onboarding.RouteMap) and route.entries is not None
    # The route map matches on the path of the autonomous systems. The rule is a regular
    # expression.
    match = route.entries[0].match
    assert match is not None
    path = match.as_path
    assert isinstance(path, onboarding.RoutingAsPath) and path.entries is not None
    (rule,) = path.entries
    assert isinstance(rule, onboarding.RoutingAsPathEntries)
    assert rule.name == 10 and rule.regex == "^64512$"
    print(f"Declared AS path entry {rule.name}: {rule.regex}")
    return path


def inspect_as_path_projection(path: onboarding.RoutingAsPath) -> None:
    native = path.object
    assert isinstance(native, net.RoutingAsPath)
    entry = native.entries["10"]
    assert isinstance(entry, net.RoutingAsPathEntry) and entry.regex == "^64512$"
    try:
        # The library does not provide the action of this entry, and it tells so.
        _ = entry.action
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"Projected AS path pattern: {entry.regex}; action {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit an action for the AS-path entry")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    inspect_acl_projection(*inspect_acl_inputs(document))
    inspect_as_path_projection(inspect_as_path(document))
