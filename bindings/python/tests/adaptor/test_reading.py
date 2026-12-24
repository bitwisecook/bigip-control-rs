# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""A device from its connections, a load that a device refuses in part, and an estate."""

import asyncio
import json
import unittest
from pathlib import Path

from bigip_control import Adaptor, AsyncAdaptor, Connection, Estate, View
from bigip_control.driver.rest import Response
from bigip_control.errors import DeniedError, UnavailableError, UnsupportedError
from bigip_control.model import ltm
from bigip_control.transport import Exchange

ARCHIVE = Path(__file__).parents[4] / "fixtures" / "tls-path" / "backup.ucs"


class Limited(Exchange):
    """A device with a pool, where the role of the account cannot read iRules."""

    def __init__(self, up: bool = True) -> None:
        self.up = up

    def send(self, request):
        if not self.up:
            raise ConnectionRefusedError
        path = request.target.partition("?")[0]
        status, body = 404, {"code": 404, "message": "not here"}
        if path == "/mgmt/tm/ltm/pool":
            pool = {"kind": "tm:ltm:pool:poolstate", "name": "web", "fullPath": "/Common/web",
                    "partition": "Common", "generation": 1}
            status, body = 200, {
                "kind": "tm:ltm:pool:poolcollectionstate", "items": [pool],
                "selfLink": "https://localhost/mgmt/tm/ltm/pool?ver=21.1.0",
            }
        elif path == "/mgmt/tm/ltm/rule":
            status, body = 403, {"code": 403, "message": "not permitted"}
        return Response(status, (("Content-Type", "application/json"),), json.dumps(body).encode())


def opened(**connections):
    return Adaptor.open(connections)


class ReadingTest(unittest.TestCase):
    def test_a_partial_load_keeps_what_the_device_gives(self) -> None:
        device = opened(east=Connection.exchange(Limited())).device("east")
        with self.assertRaises(DeniedError):
            device.load([ltm.Pool, ltm.Rule])
        view = device.load([ltm.Pool, ltm.Rule], partial=True)
        self.assertEqual(list(view.all(ltm.Pool)), ["/Common/web"])
        self.assertEqual({k: type(e) for k, e in view.refused.items()}, {"ltm/rule": DeniedError})
        with self.assertRaises(DeniedError):
            view.all(ltm.Rule)

    def test_an_estate_gives_the_view_or_the_error_of_each_device(self) -> None:
        adaptor = opened(
            east=Connection.exchange(Limited()), west=Connection.exchange(Limited(up=False)),
            backup=Connection.file(ARCHIVE),
        )
        found = Estate(adaptor).load(ltm.Pool)
        self.assertEqual(list(found["east"].all(ltm.Pool)), ["/Common/web"])
        self.assertIsInstance(found["backup"], View)
        self.assertIsInstance(found["west"], Exception)

    def test_an_archive_has_no_account_and_no_identity(self) -> None:
        device = opened(backup=Connection.file(ARCHIVE)).device("backup")
        self.assertIsNone(device.access())
        with self.assertRaises(UnsupportedError):
            device.identity()

    def test_the_async_device_has_the_same_calls(self) -> None:
        async def main() -> None:
            async with AsyncAdaptor.open({"backup": Connection.file(ARCHIVE)}) as adaptor:
                device = adaptor.device("backup")
                self.assertIsNone(await device.access())
                with self.assertRaises(UnsupportedError):
                    await device.identity()
                view = await device.load(ltm.Virtual, partial=True)
                self.assertIn("/Shop/checkout", view.all(ltm.Virtual))

        asyncio.run(main())


if __name__ == "__main__":
    unittest.main()
