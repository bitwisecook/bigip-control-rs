# SPDX-License-Identifier: MIT

"""Inspect the rules and strategy of a saved local traffic policy."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

POLICY = "/Common/checkout-paths"
STRATEGY = "/Common/checkout-match"
CONFIGURATION = """
ltm policy-strategy /Common/checkout-match {
    strategy first-match
}
ltm policy /Common/checkout-paths {
    strategy /Common/checkout-match
    requires { http }
    rules {
        images {
            description "Image paths"
            ordinal 1
        }
        account {
            description "Account paths"
            ordinal 2
        }
    }
}
"""


def inspect_policy(device: Device) -> ltm.Policy:
    # Load only the policy. It tells which profiles a virtual server must have to use it.
    view = device.load(ltm.Policy, POLICY, follow=[])
    policy = view.get(ltm.Policy, POLICY)
    assert isinstance(policy, ltm.Policy)
    links = policy.links
    assert isinstance(links, ltm.PolicyLinks)
    link = links.strategy
    assert link.name == STRATEGY and link.reason == "not-loaded"
    assert policy.requires == ("http",)
    print(f"Required feature: {policy.requires[0]}; strategy link: {link.name} ({link.reason})")
    return policy


def inspect_rules(policy: ltm.Policy) -> None:
    # Each rule has a number. Sort the rules by it, because the device reads them in that order.
    saved = []
    for name, rule in policy.rules.items():
        assert isinstance(rule, ltm.PolicyRule)
        assert rule.ordinal is not None
        saved.append((rule.ordinal, name, rule.description))
    ordered = sorted(saved)
    assert ordered == [(1, "images", "Image paths"), (2, "account", "Account paths")]
    for ordinal, name, description in ordered:
        print(f"Rule {ordinal}: {name} ({description})")


def inspect_strategy(device: Device) -> None:
    # Follow the link to the strategy. This one stops at the first rule that matches.
    view = device.load(ltm.Policy, POLICY, follow=["strategy"])
    policy = view.get(ltm.Policy, POLICY)
    assert policy is not None
    strategy = policy.strategy
    assert isinstance(strategy, ltm.PolicyStrategy)
    assert strategy.name == STRATEGY and policy.links.strategy.reason is None
    assert strategy.strategy == ltm.PolicyStrategyStrategy.FIRST_MATCH
    print(f"Loaded strategy: {strategy.name} ({strategy.strategy})")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "policy.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            policy = inspect_policy(device)
            inspect_rules(policy)
            inspect_strategy(device)
