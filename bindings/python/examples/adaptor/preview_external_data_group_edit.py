# SPDX-License-Identifier: MIT

"""Inspect the refusal for an in-place external data-group file change."""

import json

from bigip_control import Adaptor, Connection, RestDriver
from bigip_control.model import ltm
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

GROUP = "/P/regions"
GROUP_ROUTE = "/mgmt/tm/ltm/data-group/external/~P~regions"


# This carrier gives one external data group, and it accepts only reads.
class Regions(Exchange):
    verifies_tls = True

    def __init__(self) -> None:
        self.gets: list[str] = []
        self.fixture = FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])

    def send(self, request: Request) -> Response:
        assert request.method == "GET"
        self.gets.append(request.target)
        if request.target.partition("?")[0] == GROUP_ROUTE:
            data = {
                "fullPath": GROUP,
                "generation": 1,
                "externalFileName": "/P/regions-v1",
                "type": "string",
            }
            return Response(200, (), json.dumps(data).encode())
        return self.fixture.send(request)


def inspect_refusal() -> None:
    exchange = Regions()
    with Adaptor.open({"edge": RestDriver(Connection.exchange(exchange))}) as adaptor:
        device = adaptor.device("edge")
        key = device.key(ltm.DataGroupExternal, GROUP)
        # Put the name of another file in the draft. This sends no request.
        transaction = device.transaction("review-regions")
        draft: ltm.DataGroupExternalEdit = transaction.edit(key)
        draft.external_file_name = "/P/regions-v2"
        assert not exchange.gets

        # Read the present state of the data group.
        transaction.load()
        assert any(target.startswith(GROUP_ROUTE) for target in exchange.gets)
        reads = tuple(exchange.gets)
        preview = transaction.preview()
        assert not preview.is_ready() and tuple(exchange.gets) == reads and transaction.run is None
        # The preview has two blockers. This field can be set only when the object is made, and no
        # lab record permits the write.
        reasons = {blocker.code: blocker.message for blocker in preview.blockers}
        assert "can be set only at creation" in reasons["bigip.units.field"]
        assert "no capability record" in reasons["bigip.qualify.capability"]
        # The preview also shows the old name and the new name.
        (change,) = preview.changes
        assert change["path"] == ["external-file-name"]
        assert change["before"] == "/P/regions-v1" and change["edit"]["value"] == "/P/regions-v2"
        print(f"Draft file reference: {change['before']} -> {change['edit']['value']}")
        print("Preview blocker: bigip.units.field; external-file-name is creation-only")
        print("Fixture capability blocker: bigip.qualify.capability")
        print("No run or writes")
    assert exchange.fixture.commits == 0


if __name__ == "__main__":
    inspect_refusal()
