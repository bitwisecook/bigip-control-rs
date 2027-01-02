# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The async form: AsyncAdaptor on asyncio, with sync and async functions of the program."""

import asyncio
import tempfile
import unittest

from bigip_control import (
    Adaptor,
    AsyncAdaptor,
    ConflictError,
    UnsupportedError,
    Place,
    Connection,
    RestDriver,
    Providers,
    pool,
)
from bigip_control.secret import SecretLookup, SecretToken
from bigip_control import transport
from bigip_control.transport import Request, Response
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"
PROBE = "/P/probe"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 1)])


class AsyncDriver(transport.Exchange):
    """A driver with ``async def send``. It can wait before each write."""

    def __init__(self, device: FixtureDevice, pause: float = 0.0, reads: bool = False) -> None:
        self.device = device
        self.pause = pause
        self.reads = reads
        self.loops: set[int] = set()

    async def send(self, request: Request) -> Response:  # type: ignore[override]
        self.loops.add(id(asyncio.get_running_loop()))
        if self.pause and (self.reads or request.method != "GET"):
            await asyncio.sleep(self.pause)
        return self.device.send(request)


class AsyncSource:
    """An observation source with ``async def observe``. It gives nothing, so the device answers."""

    name = "async-inventory"

    def __init__(self) -> None:
        self.calls = 0

    async def observe(self, keys: list[object]) -> list[object]:
        await asyncio.sleep(0)
        self.calls += 1
        return []


class AsyncStore:
    async def resolve(self, lookup: SecretLookup) -> object:
        await asyncio.sleep(0)
        return "dummy-async"


class AsyncFormTest(unittest.TestCase):
    def test_the_async_form_gives_the_same_preview_and_outcome_as_the_sync_form(self) -> None:
        sync_device = fixture()
        tx = Adaptor.open({"east-a": RestDriver(Connection.exchange(sync_device))}).device("east-a").transaction("r-1")
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 5
        tx.load()
        expected = tx.preview().as_dict()
        self.assertTrue(tx.commit().committed)

        device = fixture()

        async def main() -> None:
            async with AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(device))}) as adaptor:
                view = await adaptor.device("east-a").load(keys=[pool(POOL)])
                self.assertEqual(len(view), 1)
                async with adaptor.device("east-a").transaction("r-1") as tx:
                    tx.edit(pool(POOL)).members["web1:8443"].ratio = 5
                    await tx.load()
                    self.assertEqual(tx.preview().as_dict(), expected)
                    outcome = await tx.commit()
                self.assertTrue(outcome.committed)
                self.assertEqual(tx.run.id if tx.run else None, outcome.run.id)
                status = await outcome.run.status()
                self.assertEqual(status.id, outcome.run.id)
                reverted = await outcome.revert()
                self.assertTrue(reverted.committed)

        asyncio.run(main())
        self.assertEqual(device.ratio(POOL, WEB1), 2)
        self.assertEqual(sync_device.ratio(POOL, WEB1), 5)

    def test_an_async_prepared_transaction_switches_on_commit_or_stops(self) -> None:
        device = fixture()
        device.add_portal("/P/portal")

        async def main() -> None:
            async with AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(device))}) as adaptor:
                east = adaptor.device("east-a")
                item = east.key("apm/policy/policy-item", "/P/portal_ent")
                async with east.transaction() as tx:
                    tx.edit(pool(POOL)).members["web1:8443"].ratio = 7
                    tx.set(item, ["caption"], "Begin")
                    prepared = await tx.prepare()
                self.assertEqual((await prepared.run.status()).state, "prepared")
                self.assertEqual(tx.run.id, prepared.run.id)
                self.assertEqual((await adaptor.run_for_request(tx.request_id)).id, prepared.run.id)
                self.assertEqual((device.ratio(POOL, WEB1), device.locks), (2, 6))
                self.assertTrue((await prepared.commit()).committed)
                async with east.transaction() as tx:
                    tx.edit(pool(POOL)).members["web1:8443"].ratio = 3
                    tx.set(item, ["caption"], "Again")
                    stopped = await (await tx.prepare()).stop()
                self.assertEqual(stopped.state, "stopped")

        asyncio.run(main())
        self.assertEqual((device.ratio(POOL, WEB1), device.locks), (7, 0))

    def test_an_async_driver_source_and_resolver_run_on_the_loop_of_the_call(self) -> None:
        device = fixture().verified()
        device.add_monitor(PROBE, 5)
        driver = AsyncDriver(device)
        driver.verifies_tls = True  # The fixture stands for a device that the driver verifies.
        source = AsyncSource()

        async def main() -> int:
            adaptor = AsyncAdaptor.open(
                {"east-a": RestDriver(Connection.exchange(driver))},
                providers=Providers.in_memory().secrets(AsyncStore()),
            )
            reads = AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
            reads.add_source("east-a", source, place=Place.ANY)
            await reads.device("east-a").load(keys=[pool(POOL)])
            tx = adaptor.device("east-a").transaction()
            tx.secret(adaptor.device("east-a").key("ltm/monitor/http", PROBE), ["password"], SecretToken("v1"))
            tx.accept_irreversible()
            await tx.load()
            outcome = await tx.commit()
            self.assertTrue(outcome.committed)
            return id(asyncio.get_running_loop())

        loop = asyncio.run(main())
        self.assertEqual(driver.loops, {loop})
        self.assertGreater(source.calls, 0)
        self.assertTrue(device.has_password(PROBE))

    def test_a_source_with_the_place_caller_runs_on_the_loop(self) -> None:
        threads: list[bool] = []

        class CallerSource:
            name = "caller"

            def observe(self, keys: list[object]) -> list[object]:
                threads.append(asyncio._get_running_loop() is not None)
                return []

        async def main() -> None:
            adaptor = AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
            adaptor.add_source("east-a", CallerSource(), place=Place.CALLER)
            await adaptor.device("east-a").load(keys=[pool(POOL)])

        asyncio.run(main())
        self.assertEqual(threads, [True])

    def test_the_sync_form_refuses_an_async_driver_and_a_running_loop(self) -> None:
        with self.assertRaises(UnsupportedError) as raised:
            Adaptor.open({"east-a": RestDriver(Connection.exchange(AsyncDriver(fixture())))})
        self.assertEqual(raised.exception.code, "bigip.call.async-in-sync")
        with self.assertRaises(UnsupportedError):
            Adaptor.open(
                {"east-a": RestDriver(Connection.exchange(fixture()))},
                providers=Providers.in_memory().secrets(AsyncStore()),
            )

        async def password(authority: str, account: str) -> str:
            return "unused"

        with self.assertRaises(UnsupportedError):
            Adaptor.open(
                {"east-a": RestDriver(Connection.exchange(fixture()))},
                providers=Providers(credentials=password),
            )
        with self.assertRaises(UnsupportedError):
            Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}).add_source("east-a", AsyncSource())

        sync = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})

        async def main() -> None:
            with self.assertRaises(RuntimeError):
                sync.device("east-a").load(keys=[pool(POOL)])
            tx = sync.device("east-a").transaction()
            tx.edit(pool(POOL)).members["web1:8443"].ratio = 5
            with self.assertRaises(RuntimeError):
                tx.commit()

        asyncio.run(main())

    def test_a_cancellation_before_admission_ends_the_request(self) -> None:
        device = fixture()
        driver = AsyncDriver(device, pause=0.2, reads=True)

        async def main() -> None:
            adaptor = AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(driver))})
            tx = adaptor.device("east-a").transaction("r-early")
            tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
            with self.assertRaises(TimeoutError):
                async with asyncio.timeout(0.05):
                    await tx.commit()
            self.assertIsNone(tx.run)
            await asyncio.sleep(0.5)
            self.assertIsNone(tx.run)

        asyncio.run(main())
        self.assertEqual(device.commits, 0)
        self.assertTrue(all(method == "GET" for method, _ in device.log))

    def test_a_cancellation_after_admission_stops_the_wait_and_not_the_run(self) -> None:
        device = fixture()
        driver = AsyncDriver(device, pause=0.2)
        with tempfile.TemporaryDirectory() as journal:

            async def main() -> None:
                adaptor = AsyncAdaptor.open(
                    {"east-a": RestDriver(Connection.exchange(driver))}, providers=Providers.journal(journal)
                )
                tx = adaptor.device("east-a").transaction("r-late")
                tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
                waiter = asyncio.ensure_future(tx.commit())
                while tx.run is None:
                    await asyncio.sleep(0.005)
                waiter.cancel()
                with self.assertRaises(asyncio.CancelledError):
                    await waiter
                run = tx.run
                outcome = await run.outcome()
                self.assertTrue(outcome.committed)
                again = await adaptor.run(run.id)
                self.assertEqual(again.id, run.id)

            asyncio.run(main())
        self.assertEqual(device.ratio(POOL, WEB1), 6)
        self.assertEqual(device.commits, 1)

    def test_a_transaction_has_one_owner(self) -> None:
        device = fixture()
        driver = AsyncDriver(device, pause=0.2, reads=True)

        async def main() -> None:
            adaptor = AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(driver))})
            tx = adaptor.device("east-a").transaction()
            tx.edit(pool(POOL)).members["web1:8443"].ratio = 4
            first = asyncio.ensure_future(tx.load())
            await asyncio.sleep(0.05)
            with self.assertRaises(ConflictError) as raised:
                await tx.qualify()
            self.assertEqual(raised.exception.code, "bigip.transaction.busy")
            with self.assertRaises(ConflictError):
                tx.preview()
            await first
            self.assertTrue(tx.preview().changes)

        asyncio.run(main())

    def test_each_loop_works(self) -> None:
        device = fixture()
        adaptor = AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        async def load() -> int:
            return len(await adaptor.device("east-a").load(keys=[pool(POOL)]))

        for _ in range(3):
            self.assertEqual(asyncio.run(load()), 1)


if __name__ == "__main__":
    unittest.main()
