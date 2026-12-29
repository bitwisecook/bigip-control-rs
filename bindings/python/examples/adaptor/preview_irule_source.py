# SPDX-License-Identifier: MIT

"""Preview a local iRule draft against a read-only in-memory exchange."""

import json

from bigip_control import Adaptor, Connection, Device, RestDriver
from bigip_control.model import ltm
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

RULE = "/Common/review-rule"
SOURCE = "when HTTP_REQUEST { pool /Common/review }"
UPDATED_SOURCE = "when HTTP_REQUEST { pool /Common/review-next }"


class RuleFixture(Exchange):
    """Supply one saved rule and use the standard fixture for other read replies."""

    def __init__(self) -> None:
        self.base = FixtureDevice.with_pool("/Common/review", [])
        self.methods: list[str] = []

    def send(self, request: Request) -> Response:
        self.methods.append(request.method)
        if request.method != "GET":
            raise AssertionError("This exchange accepts only reads")
        if request.target.partition("?")[0] == "/mgmt/tm/ltm/rule/~Common~review-rule":
            record = {
                "name": "review-rule",
                "fullPath": RULE,
                "generation": 12,
                "apiAnonymous": SOURCE,
            }
            return Response(200, (), json.dumps(record).encode())
        return self.base.send(request)


def inspect_source(device: Device) -> ltm.Rule:
    view = device.load(ltm.Rule, RULE, follow=[])
    rule = view.get(ltm.Rule, RULE)
    assert isinstance(rule, ltm.Rule) and rule.definition == SOURCE
    links = rule.links
    assert isinstance(links, ltm.RuleLinks)
    link = links.signing_key
    assert link.name is None and link.reason == "not-configured"
    print(f"Rule: {rule.name}; signing-key link: {link.reason}")
    return rule


def preview_whitespace(device: Device, rule: ltm.Rule) -> None:
    tx = device.transaction()
    draft = tx.edit(rule)
    assert isinstance(draft, ltm.RuleEdit)
    draft.definition = f"\n \n{SOURCE}\n"
    tx.load(timeout=10)
    preview = tx.preview()
    (change,) = preview.changes
    assert change["classification"] == "no_change"
    assert not preview.units and not preview.blockers
    print(f"Outer whitespace: {change['classification']}; units {len(preview.units)}")


def preview_source_change(device: Device, rule: ltm.Rule) -> None:
    tx = device.transaction()
    draft = tx.edit(rule)
    assert isinstance(draft, ltm.RuleEdit)
    draft.definition = UPDATED_SOURCE
    assert rule.definition == SOURCE
    tx.load(timeout=10)
    preview = tx.preview()
    (change,) = preview.changes
    assert change["path"] == ["code"]
    assert change["before"] == SOURCE and change["edit"]["value"] == UPDATED_SOURCE
    assert preview.is_ready() and len(preview.units) == 1
    print(f"Changed source: {change['classification']}; units {len(preview.units)}")


if __name__ == "__main__":
    fixture = RuleFixture()
    with Adaptor.open({"review": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("review")
        rule = inspect_source(device)
        preview_whitespace(device, rule)
        preview_source_change(device, rule)
        assert device.load(ltm.Rule, RULE).get(ltm.Rule, RULE).definition == SOURCE
    assert fixture.methods and set(fixture.methods) == {"GET"}
    print("Fixture received only reads; saved source unchanged")
