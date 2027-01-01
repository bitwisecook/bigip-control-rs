# SPDX-License-Identifier: MIT

"""Inspect two reports about one object through ordered in-memory drivers."""

import json

from bigip_control import Adaptor, Connection, RestDriver, SourceDifference, TmshDriver
from bigip_control.driver.rest import Response
from bigip_control.transport import Exchange, Request
from bigip_control.transport.fixture import FixtureDevice

NAME = "/P/source-sample"
POLICIES = "/mgmt/tm/asm/policies"
POLICY = f"{POLICIES}/fixture-policy"


# This carrier gives one WAF policy. The caller sets its description, and if it has the readiness
# period.
class PolicyReplies(Exchange):
    verifies_tls = True

    def __init__(self, identity: FixtureDevice, description: str, include_period: bool) -> None:
        self.identity = identity
        self.description = description
        self.include_period = include_period

    def send(self, request: Request) -> Response:
        assert request.method == "GET"
        path = request.target.partition("?")[0]
        if path == POLICIES:
            reply = {"items": [{"fullPath": NAME, "id": "fixture-policy"}]}
        elif path == POLICY:
            reply = {"fullPath": NAME, "name": "source-sample", "description": self.description}
        elif path == f"{POLICY}/general":
            reply = {"enforcementReadinessPeriod": 7} if self.include_period else {}
        elif path.startswith(POLICY + "/"):
            reply = {"items": []}
        else:
            return self.identity.send(request)
        return Response(200, (), json.dumps(reply).encode())


def compare() -> None:
    # Make two sources for one device. They give different descriptions of the same policy. Only
    # the second source has the readiness period.
    identity = FixtureDevice.with_pool("/P/node-pool", [("/P/node:80", 1)]).verified()
    first = PolicyReplies(identity, "First source", include_period=False)
    second = PolicyReplies(identity, "Second source", include_period=True)
    rest = RestDriver(Connection.exchange(first))
    tmsh = TmshDriver(Connection.fixture(identity), asm=Connection.exchange(second))
    # Put REST first in the list. The adaptor keeps the value of the first source that has the
    # field.
    with Adaptor.open({"edge": [rest, tmsh]}) as adaptor:
        device = adaptor.device("edge")
        key = device.key("asm/policy", NAME)
        # Load the policy from both sources.
        view = device.load(keys=[key])
        observation = view.observation(key)
        assert observation is not None
        # REST did not read this field, so the value comes from the second driver. The observation
        # keeps the name of the source.
        assert observation.field("enforcement-readiness-period").value == 7
        assert observation.source_of("enforcement-readiness-period") == "tmsh"
        print("Unread field supplied by tmsh: enforcement-readiness-period")

        # Both sources have a description, and the two texts are different. The view keeps the
        # first one and records the difference.
        difference: SourceDifference
        difference, = view.differences()
        assert difference.key == key and difference.field == "description"
        assert difference.kept is not None and difference.kept.value == "First source"
        assert observation.field("description").value == difference.kept.value
        assert difference.source == "rest"
        (alternate, field), = difference.others
        assert alternate == "tmsh" and field.value == "Second source"
        print(f"Kept {difference.field} from {difference.source}: {difference.kept.value}")
        print(f"Alternate from {alternate}: {field.value}")
    # The device got no write.
    assert identity.commits == 0


if __name__ == "__main__":
    compare()
