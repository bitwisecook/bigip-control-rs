# SPDX-License-Identifier: MIT

"""Preview two HTTP profile changes against a local exchange that accepts only GET."""

import argparse
import json

from bigip_control import Adaptor, Connection, Device, RestDriver
from bigip_control.model import ltm
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

HTTP = "/P/edge-http"
HTTP2 = "/P/edge-h2"
HTTP_ROUTE = "/mgmt/tm/ltm/profile/http/~P~edge-http"
HTTP2_ROUTE = "/mgmt/tm/ltm/profile/http2/~P~edge-h2"
LISTENER = "/P/listener"
LISTENER_ROUTE = "/mgmt/tm/ltm/virtual/~P~listener"


# This carrier gives two profiles and a virtual server. It accepts only reads.
class Profiles(Exchange):
    verifies_tls = True

    def __init__(self) -> None:
        self.gets: list[str] = []
        self.fixture = FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])

    def send(self, request: Request) -> Response:
        assert request.method == "GET"
        self.gets.append(request.target)
        target = request.target.partition("?")[0]
        if target == HTTP_ROUTE:
            data = {"fullPath": HTTP, "generation": 1, "requestChunking": "preserve"}
        elif target == HTTP2_ROUTE:
            data = {"fullPath": HTTP2, "generation": 1, "concurrentStreamsPerConnection": 24}
        elif target == LISTENER_ROUTE:
            data = {
                "fullPath": LISTENER,
                "generation": 1,
                "destination": "/P/192.0.2.7:443",
                "profilesReference": {
                    "link": f"https://localhost{LISTENER_ROUTE}/profiles",
                    "isSubcollection": True,
                    "items": [{"name": "edge-h2", "partition": "P", "fullPath": HTTP2, "context": "clientside"}],
                },
            }
        else:
            return self.fixture.send(request)
        return Response(200, (), json.dumps(data).encode())


def preview_http(device: Device, exchange: Profiles) -> None:
    key = device.key(ltm.ProfileHttp, HTTP)
    transaction = device.transaction("review-http")
    before = len(exchange.gets)
    # Each profile class has its own draft class, with a type for each field.
    draft: ltm.ProfileHttpEdit = transaction.edit(key)
    draft.request_chunking = ltm.ProfileHttpRequestChunking.RECHUNK
    assert len(exchange.gets) == before

    # Read the present state. The preview after it sends nothing.
    transaction.load()
    reads = tuple(exchange.gets)
    preview = transaction.preview()
    (change,) = preview.changes
    assert change["path"] == ["request-chunking"] and change["edit"]["value"] == "rechunk"
    assert preview.is_ready() and tuple(exchange.gets) == reads and transaction.run is None
    print("HTTP draft: request chunking rechunk; preview ready")


def preview_http2(device: Device, exchange: Profiles) -> None:
    key = device.key(ltm.ProfileHttp2, HTTP2)
    transaction = device.transaction("review-http2")
    before = len(exchange.gets)
    # Change the number of the streams that one connection can have.
    draft: ltm.ProfileHttp2Edit = transaction.edit(key)
    draft.concurrent_streams_per_connection = 32
    assert len(exchange.gets) == before

    transaction.load()
    reads = tuple(exchange.gets)
    preview = transaction.preview()
    (change,) = preview.changes
    assert change["path"] == ["concurrent-streams-per-connection"]
    assert change["before"] == 24 and change["edit"]["value"] == 32
    # The library has no lab record for this field, so the preview has a blocker.
    (blocker,) = preview.blockers
    assert blocker.code == "bigip.qualify.capability"
    assert not preview.is_ready() and tuple(exchange.gets) == reads and transaction.run is None
    print(f"HTTP/2 draft: 32 concurrent streams per connection; {blocker.code}")


def preview_attachment(device: Device, exchange: Profiles) -> None:
    key = device.key(ltm.Virtual, LISTENER)
    transaction = device.transaction("review-profile-context")
    # The attachment of a profile is a part of the virtual server. Change the side on which the
    # profile works.
    virtual: ltm.VirtualEdit = transaction.edit(key)
    attachment: ltm.VirtualProfileEdit = virtual.profiles[HTTP2]
    attachment.context = ltm.VirtualProfileContext.SERVERSIDE
    assert not exchange.gets

    transaction.load()
    reads = tuple(exchange.gets)
    preview = transaction.preview()
    (change,) = preview.changes
    assert change["key"]["name"] == LISTENER
    assert change["path"] == ["profiles", HTTP2, "context"]
    assert change["before"] == "clientside" and change["edit"]["value"] == "serverside"
    assert preview.is_ready() and tuple(exchange.gets) == reads and transaction.run is None
    print("Attachment draft: /P/edge-h2, clientside -> serverside")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--attachment", action="store_true", help="preview a named virtual profile attachment change")
    args = parser.parse_args()
    # Open an adaptor on the carrier. Each part makes a preview and no commit.
    exchange = Profiles()
    with Adaptor.open({"edge": RestDriver(Connection.exchange(exchange))}) as adaptor:
        device = adaptor.device("edge")
        if args.attachment:
            preview_attachment(device, exchange)
        else:
            preview_http(device, exchange)
            preview_http2(device, exchange)
    assert exchange.fixture.commits == 0
    print("No runs or writes")
