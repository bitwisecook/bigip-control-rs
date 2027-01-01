# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The deployment of an AS3 tenant and of an application that FAST renders."""

import asyncio
from pathlib import Path
import unittest

from bigip_control import (
    Adaptor, AsyncAdaptor, AsyncTransaction, BigipError, Connection, FastApplication, InvalidError,
    RestDriver, Transaction, UnsupportedError, pool,
)
from bigip_control.document import as3, fast
from bigip_control.transport import Exchange, Request, Response
from bigip_control.transport.fixture import FixtureDevice

FOLDER = Path(__file__).resolve().parents[4] / "fixtures" / "as3-deployment"
DECLARATION = (FOLDER / "declaration.json").read_text()
RENDER = (FOLDER / "render.json").read_text()


class Replies(Exchange):
    def __init__(self) -> None:
        lines = (FOLDER / "replies.tsv").read_text().splitlines()
        self.replies = {(method, path): (int(status), body)
                        for method, path, status, body in (line.split("\t") for line in lines)}

    def send(self, request: Request) -> Response:
        status, body = self.replies[request.method, request.target.partition("?")[0]]
        return Response(status, (), body.encode())


class As3Test(unittest.TestCase):
    def setUp(self) -> None:
        self.device = Adaptor.open({"edge": RestDriver(Connection.exchange(Replies()))}).device("edge")

    def check(self, change: Transaction | AsyncTransaction) -> None:
        review = change.tenant_reviews["Shop"]
        self.assertEqual((review.version, review.lock_key, review.drift), ("3.56.0-10", None, []))
        [made] = review.changes
        self.assertEqual((made.effect, made.kind, made.path), ("create", "ltm/pool", "/Shop/A1/web"))
        self.assertEqual(made.key, pool("/Shop/A1/web"))
        self.assertEqual((made.properties, made.only_secrets), ([], False))

    def refused(self, change: Transaction, operation: str) -> None:
        with self.assertRaises(UnsupportedError) as raised:
            change.qualify()
        self.assertEqual(raised.exception.code, "bigip.qualify.capability")
        self.assertIn(operation, str(raised.exception))

    def test_a_tenant_comes_from_text_or_from_a_document(self) -> None:
        for declaration in (DECLARATION, as3.parse(DECLARATION)):
            change = self.device.as3_workload(declaration, "Shop", owner="payments")
            self.assertEqual(change.tenant_reviews, {})
            change.compare(timeout=10)
            self.check(change)
            self.refused(change, "deploy@3.56.0-10")

    def test_fast_renders_an_application(self) -> None:
        for request in (RENDER, fast.parse(RENDER)):
            made = self.device.fast_render(request, timeout=10)
            self.assertEqual((made.template, made.tenant, made.name), ("own/pool", "Shop", "A1"))
            self.assertEqual(made.declaration["Shop"]["A1"]["web"]["class"], "Pool")
            change = self.device.fast_workload(made, owner="payments")
            change.compare()
            self.check(change)
            self.refused(change, "deploy-application@3.56.0-10")

    def test_a_wrong_request_is_an_error_without_the_text(self) -> None:
        with self.assertRaises(InvalidError) as invalid:
            self.device.as3_workload('{"a": hidden}', "Shop", owner="payments")
        self.assertEqual(invalid.exception.code, "bigip.preview.as3")
        self.assertNotIn("hidden", str(invalid.exception))
        for call in (
            lambda: self.device.as3_workload(DECLARATION, "Other", owner="payments"),
            lambda: self.device.as3_retirement("Common", owner="payments"),
            lambda: self.device.fast_retirement("Shop", "a/b", owner="payments"),
        ):
            with self.assertRaises(InvalidError) as raised:
                call()
            self.assertEqual(raised.exception.code, "bigip.preview.path")
            self.assertNotIn("hidden", str(raised.exception))
        with self.assertRaises(BigipError) as refused:
            self.device.fast_render('{"name": "own"}')
        self.assertEqual(refused.exception.code, "bigip.fast.invalid")
        with self.assertRaises(TypeError):
            FastApplication()  # type: ignore[call-arg]

    def test_a_removal_needs_no_read(self) -> None:
        self.assertIsNotNone(self.device.as3_retirement("Shop", owner="payments").request_id)
        self.assertIsNotNone(self.device.fast_retirement("Shop", "A1", owner="payments").request_id)

    def test_a_run_without_as3_has_no_temporary_file(self) -> None:
        lab = FixtureDevice.with_pool("/P/web", [("/P/web1:80", 1)])
        change = Adaptor.open({"edge": RestDriver(Connection.exchange(lab))}).device("edge").transaction()
        change.set(pool("/P/web"), ["members", "/P/web1:80", "ratio"], 2)
        self.assertEqual(change.commit().run.temporary_files(), [])

    def test_the_async_form_has_the_same_calls(self) -> None:
        async def run() -> None:
            adaptor = AsyncAdaptor.open({"edge": RestDriver(Connection.exchange(Replies()))})
            device = adaptor.device("edge")
            change = device.as3_workload(DECLARATION, "Shop", owner="payments")
            await change.compare()
            self.check(change)
            change = device.fast_workload(await device.fast_render(RENDER), owner="payments")
            await change.compare()
            self.check(change)
            device.as3_retirement("Shop", owner="payments")
            device.fast_retirement("Shop", "A1", owner="payments")

        asyncio.run(run())


if __name__ == "__main__":
    unittest.main()
