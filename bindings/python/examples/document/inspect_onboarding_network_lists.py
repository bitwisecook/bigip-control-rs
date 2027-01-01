# SPDX-License-Identifier: MIT

"""Read declared firewall selectors and compare the local native projections."""

from bigip_control.document import onboarding
from bigip_control.errors import NotLoadedError, UnsupportedError
from bigip_control.model import net, security

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "officeNetworks": {"class": "NetAddressList", "addresses": ["192.0.2.0/24", "198.51.100.40"],
            "remark": "Reviewed sources"},
        "reviewPorts": {"class": "NetPortList", "ports": [443, "8443-8444"], "remark": "Reviewed source ports"},
        "reviewPolicy": {"class": "FirewallPolicy", "remark": "Local review fixture", "rules": [
            {"name": "officeService", "action": "accept", "protocol": "tcp", "loggingEnabled": True,
             "source": {"addressLists": ["officeNetworks"], "portLists": ["reviewPorts"]}},
            {"name": "defaultDrop", "action": "drop"},
        ]},
    },
}


def inspect_rules(policy: onboarding.FirewallPolicy) -> onboarding.FirewallPolicyRules:
    assert policy.rules is not None
    # The first rule accepts some sources. The last rule drops all other traffic.
    rule, default = policy.rules
    assert isinstance(rule, onboarding.FirewallPolicyRules)
    assert rule.name == "officeService" and rule.action == onboarding.FirewallPolicyRulesAction.ACCEPT
    assert rule.protocol == onboarding.FirewallPolicyRulesProtocol.TCP and rule.logging_enabled is True
    assert default.name == "defaultDrop" and default.action == onboarding.FirewallPolicyRulesAction.DROP
    print(f"Declared rules: {rule.name} {rule.action}/{rule.protocol}, log {rule.logging_enabled}; {default.name} {default.action}")
    return rule


def inspect_source(rule: onboarding.FirewallPolicyRules) -> None:
    source = rule.source
    assert isinstance(source, onboarding.FirewallPolicyRulesSource)
    assert source.address_lists is not None and source.port_lists is not None
    # Follow the references from the rule to its lists.
    (networks,) = source.address_lists
    (ports,) = source.port_lists
    assert isinstance(networks, onboarding.NetAddressList) and isinstance(ports, onboarding.NetPortList)
    inspect_networks(networks)
    inspect_ports(ports)


def inspect_networks(networks: onboarding.NetAddressList) -> None:
    assert networks.addresses == ("192.0.2.0/24", "198.51.100.40")
    # A list makes a native object of its own.
    native_networks = networks.object
    assert isinstance(native_networks, net.AddressList)
    assert native_networks.description == networks.remark == "Reviewed sources"
    print(f"Declared addresses: {', '.join(networks.addresses)}; projected list {native_networks.name}")


def inspect_ports(ports: onboarding.NetPortList) -> None:
    # A port can be a number or a range.
    assert ports.ports == (443, "8443-8444")
    native_ports = ports.object
    assert isinstance(native_ports, net.PortList)
    assert native_ports.description == ports.remark == "Reviewed source ports"
    print(f"Declared ports: {', '.join(map(str, ports.ports))}; projected list {native_ports.name}")


def inspect_projection(policy: onboarding.FirewallPolicy) -> None:
    native = policy.object
    assert isinstance(native, security.FirewallPolicy)
    assert native.description == policy.remark == "Local review fixture"
    assert set(native.rules) == {"officeService", "defaultDrop"}
    native_rule = native.rules["officeService"]
    assert isinstance(native_rule, security.FirewallPolicyRule)
    # The library could not parse the rules of this native object, so a typed read gives an error.
    for getter in (lambda: native_rule.action, lambda: native_rule.ip_protocol, lambda: native_rule.log):
        try:
            getter()
        except NotLoadedError as error:
            assert error.code == "bigip.view.not-loaded"
        else:
            raise AssertionError("Expected the fixture projection to leave this rule field unread")
    try:
        # The library does not provide this field at all, and that error is a different one.
        _ = native_rule.source_address_lists
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
    else:
        raise AssertionError("Expected the fixture projection to omit the typed source address lists")
    print(f"Projected rules: {', '.join(sorted(native.rules))}; action, protocol and log bigip.view.not-loaded; source address lists bigip.view.not-provided")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    policy = document.at("/Common/reviewPolicy")
    assert isinstance(policy, onboarding.FirewallPolicy)
    inspect_source(inspect_rules(policy))
    inspect_projection(policy)
