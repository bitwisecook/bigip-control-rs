# SPDX-License-Identifier: MIT

"""Read and preview distinct client and server SSL profile fields locally."""

import json

from bigip_control import Adaptor, Connection, RestDriver
from bigip_control.driver.rest import Response
from bigip_control.model.ltm import ProfileClientSsl, ProfileClientSslEdit, ProfileServerSsl, ProfileServerSslEdit
from bigip_control.transport import Exchange, Request
from bigip_control.transport.fixture import FixtureDevice

FRONT = "/P/frontend"
BACK = "/P/backend"
FRONT_ROUTE = "/mgmt/tm/ltm/profile/client-ssl/~P~frontend"
BACK_ROUTE = "/mgmt/tm/ltm/profile/server-ssl/~P~backend"


# This carrier gives a client SSL profile and a server SSL profile. It accepts only reads.
class Profiles(Exchange):
    verifies_tls = True

    def __init__(self) -> None:
        self.calls: list[tuple[str, str]] = []
        self.device = FixtureDevice.with_pool("/P/node-pool", [("/P/node:80", 1)])

    def send(self, request: Request) -> Response:
        assert request.method == "GET"
        self.calls.append((request.method, request.target))
        path = request.target.partition("?")[0]
        if path == FRONT_ROUTE:
            data = {"fullPath": FRONT, "generation": 1, "serverName": "web-old.example.test"}
        elif path == BACK_ROUTE:
            data = {"fullPath": BACK, "generation": 1, "authenticateName": "old-backend.example.test",
                    "serverName": "upstream-sni.example.test"}
        else:
            return self.device.send(request)
        return Response(200, (), json.dumps(data).encode())


def preview_profile_edits() -> None:
    fixture = Profiles()
    with Adaptor.open({"edge": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("edge")
        front = device.key(ProfileClientSsl, FRONT)
        back = device.key(ProfileServerSsl, BACK)
        baseline = device.load(keys=[front, back])
        # A server SSL profile has two names. One is for the check of the certificate, and the
        # other goes into the TLS handshake.
        observed: ProfileServerSsl = baseline[back]
        assert observed.authenticate_name == "old-backend.example.test"
        assert observed.server_name == "upstream-sni.example.test"
        print(f"Server SSL: expected certificate name {observed.authenticate_name}; SNI {observed.server_name}")

        before = len(fixture.calls)
        transaction = device.transaction("review-profiles")
        # Each class has its own fields. Put one new name in each draft.
        client: ProfileClientSslEdit = transaction.edit(front)
        server: ProfileServerSslEdit = transaction.edit(back)
        client.server_name = "web-new.example.test"
        server.authenticate_name = "new-backend.example.test"
        assert len(fixture.calls) == before

        # Read the present state of the two profiles.
        transaction.load()
        reads = len(fixture.calls)
        preview = transaction.preview()
        # One preview shows the two changes.
        targets = {change["key"]["name"]: (change["path"], change["edit"]["value"]) for change in preview.changes}
        assert targets == {
            FRONT: (["server-name"], "web-new.example.test"),
            BACK: (["authenticate-name"], "new-backend.example.test"),
        }
        assert preview.is_ready() and transaction.run is None and len(fixture.calls) == reads
        print("Client draft: server-name web-new.example.test")
        print("Server draft: authenticate-name new-backend.example.test")
    assert fixture.device.commits == 0


if __name__ == "__main__":
    preview_profile_edits()
