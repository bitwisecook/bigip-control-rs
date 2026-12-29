# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Inspect, edit and revert one source address-list reference in a firewall fixture."""

from bigip_control import Adaptor, Connection, Device, RestDriver, Transaction
from bigip_control.model import security
from bigip_control.transport.fixture import FixtureDevice

POLICY = "/P/review"
RULE = "partner"
NEIGHBOUR = "monitoring"
CURRENT = "/P/current-sources"
REPLACEMENT = "/P/reviewed-sources"
OTHER = "/P/monitoring-sources"


def inspect_firewall_rule(device: Device) -> security.FirewallPolicy:
    key = device.key(security.FirewallPolicy, POLICY)
    view = device.load(security.FirewallPolicy, POLICY, follow=[])
    policy = view.get(key)
    assert isinstance(policy, security.FirewallPolicy)
    rule = policy.rules[RULE]
    assert isinstance(rule, security.FirewallPolicyRule)
    links = rule.links
    assert isinstance(links, security.FirewallPolicyRuleLinks)
    (source,) = links.source_address_lists
    assert rule.source_address_lists.names == (CURRENT,)
    assert source.name == CURRENT and source.reason == "not-loaded"
    print(f"Configured source: {source.name} ({source.reason})")
    return policy


def draft_firewall_rule(device: Device, policy: security.FirewallPolicy, fixture: FixtureDevice) -> Transaction:
    tx = device.transaction()
    draft = tx.edit(policy)
    assert isinstance(draft, security.FirewallPolicyEdit)
    edit = draft.rules[RULE]
    assert isinstance(edit, security.FirewallPolicyRuleEdit)
    edit.source_address_lists = [REPLACEMENT]
    assert fixture.enforced_lists(POLICY, RULE) == [CURRENT]
    tx.load(timeout=10)
    preview = tx.preview()
    assert preview.is_ready() and len(preview.units) == 2
    print(f"Preview: {len(preview.units)} units; enforced source: {CURRENT}")
    return tx


def apply_firewall_rule(tx: Transaction, fixture: FixtureDevice) -> None:
    outcome = tx.commit(timeout=10)
    assert outcome.committed
    assert fixture.enforced_lists(POLICY, RULE) == [REPLACEMENT]
    assert fixture.enforced_lists(POLICY, NEIGHBOUR) == [OTHER]
    print(f"Applied source: {REPLACEMENT}; neighbour: {OTHER}")
    restored = outcome.revert(timeout=10)
    assert restored.committed
    assert fixture.enforced_lists(POLICY, RULE) == [CURRENT]
    assert fixture.enforced_lists(POLICY, NEIGHBOUR) == [OTHER]
    print(f"Restored source: {CURRENT}; neighbour: {OTHER}")


if __name__ == "__main__":
    fixture = FixtureDevice.with_pool("/P/checkout", [])
    fixture.add_firewall_policy(POLICY, [(RULE, CURRENT), (NEIGHBOUR, OTHER)], False)
    with Adaptor.open({"review": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("review")
        policy = inspect_firewall_rule(device)
        tx = draft_firewall_rule(device, policy, fixture)
        apply_firewall_rule(tx, fixture)
