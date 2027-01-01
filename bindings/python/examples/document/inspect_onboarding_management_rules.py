# SPDX-License-Identifier: MIT

"""Read an onboarding management firewall and its local native projection."""

from bigip_control.document import Document, onboarding
from bigip_control.errors import UnsupportedError
from bigip_control.model import security

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "managementAccess": {
            "class": "ManagementIpFirewall", "label": "Management access review",
            "rules": [
                {
                    "name": "approvedAdminSources", "action": "accept", "protocol": "tcp", "loggingEnabled": True,
                    "source": {"addressLists": ["trustedAdmin"]},
                    "destination": {"portLists": ["httpsOnly"]},
                },
                {"name": "defaultDrop", "action": "drop", "loggingEnabled": True},
            ],
        },
        "trustedAdmin": {"class": "FirewallAddressList", "addresses": ["192.0.2.0/24"]},
        "httpsOnly": {"class": "FirewallPortList", "ports": [443]},
    },
}


def inspect_ends(rule: onboarding.ManagementIpFirewallRules) -> None:
    source, destination = rule.source, rule.destination
    assert isinstance(source, onboarding.FirewallRuleEnd)
    assert isinstance(destination, onboarding.FirewallRuleEnd)
    assert source.address_lists is not None and destination.port_lists is not None
    # The rule refers to lists of addresses and ports. Follow the references.
    (addresses,) = source.address_lists
    (ports,) = destination.port_lists
    assert isinstance(addresses, onboarding.FirewallAddressList)
    assert isinstance(ports, onboarding.FirewallPortList)
    assert addresses.addresses == ("192.0.2.0/24",) and ports.ports == (443,)
    print(f"Declared approved source {addresses.addresses[0]}, destination port {ports.ports[0]}")


def inspect_declared(document: Document) -> onboarding.ManagementIpFirewall:
    management = document.at("/Common/managementAccess")
    assert isinstance(management, onboarding.ManagementIpFirewall) and management.rules is not None
    # The order is important. The first rule permits the administrators, and the last rule drops
    # all other traffic.
    accept, drop = management.rules
    assert isinstance(accept, onboarding.ManagementIpFirewallRules)
    assert (accept.name, drop.name) == ("approvedAdminSources", "defaultDrop")
    assert accept.action == onboarding.ManagementIpFirewallRulesAction.ACCEPT
    assert accept.protocol == onboarding.ManagementIpFirewallRulesProtocol.TCP
    assert drop.action == onboarding.ManagementIpFirewallRulesAction.DROP
    assert accept.logging_enabled and drop.logging_enabled
    print(f"Declared rules: {accept.name} {accept.action}/{accept.protocol}, {drop.name} {drop.action}")
    inspect_ends(accept)
    return management


def inspect_native(management: onboarding.ManagementIpFirewall) -> None:
    projected = management.object
    assert isinstance(projected, security.FirewallManagementIpRules)
    assert projected.name == "" and tuple(projected.rules) == ("approvedAdminSources", "defaultDrop")
    # The native object has the same rules, and it gives them by name.
    allowed = projected.rules["approvedAdminSources"]
    dropped = projected.rules["defaultDrop"]
    assert isinstance(allowed, security.FirewallManagementIpRulesRules)
    assert (allowed.action, allowed.ip_protocol, allowed.log) == ("accept", "tcp", True)
    assert (dropped.action, dropped.log) == ("drop", True)
    try:
        # The declaration does not set this field, so a typed read gives an error.
        _ = allowed.status
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"Projected singleton: {allowed.action}/{allowed.ip_protocol}, {dropped.action}; status {error.code}")
    else:
        raise AssertionError("Expected the fixture projection to omit native rule status")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    inspect_native(inspect_declared(document))
