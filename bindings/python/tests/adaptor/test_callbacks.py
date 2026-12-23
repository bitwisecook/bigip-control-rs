# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""A callback that calls the library again, and one that is in use when the program lets go of it."""

from __future__ import annotations

import asyncio
import gc
import threading
import unittest
import weakref
from collections.abc import Callable

from bigip_control import Adaptor, AsyncAdaptor, Connection, RestDriver, pool, transport
from bigip_control.errors import CancelledError, ConflictError
from bigip_control.transport import Request, Response
from bigip_control.transport.fixture import FixtureDevice

POOL = pool("/P/checkout")
WAIT = 20


class Driver(transport.Exchange):
    """A driver that runs `hook` one time, before the first request."""

    def __init__(self) -> None:
        self.device = FixtureDevice.with_pool("/P/checkout", [("/P/web1:8443", 2)])
        self.hook: Callable[[], object] | None = None

    def send(self, request: Request) -> Response:
        hook, self.hook = self.hook, None
        if hook:
            hook()
        return self.device.send(request)


def opened(driver: transport.Exchange) -> Adaptor:
    return Adaptor.open({"edge": RestDriver(Connection.exchange(driver))})


class CallbackTest(unittest.TestCase):
    def test_a_driver_can_load_from_the_device_that_calls_it(self) -> None:
        driver = Driver()
        edge = opened(driver).device("edge")
        nested: list[int] = []
        driver.hook = lambda: nested.append(len(edge.load(keys=[POOL], timeout=WAIT)))
        self.assertEqual(len(edge.load(keys=[POOL], timeout=WAIT)), 1)
        self.assertEqual(nested, [1])

    def test_a_driver_cannot_change_the_transaction_that_calls_it(self) -> None:
        driver = Driver()
        tx = opened(driver).device("edge").transaction()
        tx.edit(POOL).members["web1:8443"].ratio = 5
        codes: list[str] = []

        def again() -> None:
            try:
                tx.load(timeout=WAIT)
            except ConflictError as error:
                codes.append(error.code)

        driver.hook = again
        self.assertTrue(tx.commit(timeout=WAIT).committed)
        self.assertEqual(codes, ["bigip.transaction.busy"])

    def test_a_call_ends_after_the_program_let_go_of_the_adaptor(self) -> None:
        driver = Driver()
        started, release = threading.Event(), threading.Event()

        def hold() -> None:
            started.set()
            release.wait(WAIT)

        driver.hook = hold
        gone = weakref.ref(driver)
        sizes: list[int] = []
        adaptor = opened(driver)
        thread = threading.Thread(
            target=lambda edge: sizes.append(len(edge.load(keys=[POOL], timeout=WAIT))), args=(adaptor.device("edge"),)
        )
        thread.start()
        self.assertTrue(started.wait(WAIT))
        del adaptor, driver
        gc.collect()
        self.assertIsNotNone(gone())
        release.set()
        thread.join(WAIT)
        self.assertEqual(sizes, [1])
        del thread
        gc.collect()
        self.assertIsNone(gone())

    def test_a_late_answer_after_close_has_no_effect(self) -> None:
        class Slow(transport.Exchange):
            def __init__(self) -> None:
                self.device = Driver().device
                self.started = asyncio.Event()

            async def send(self, request: Request) -> Response:  # type: ignore[override]
                self.started.set()
                await asyncio.sleep(0.05)
                return self.device.send(request)

        async def main() -> weakref.ref[Slow]:
            driver = Slow()
            async with AsyncAdaptor.open({"edge": RestDriver(Connection.exchange(driver))}) as adaptor:
                task = asyncio.ensure_future(adaptor.device("edge").load(keys=[POOL]))
                await asyncio.wait_for(driver.started.wait(), WAIT)
                task.cancel()
                with self.assertRaises((asyncio.CancelledError, CancelledError)):
                    await task
            await asyncio.sleep(0.1)
            return weakref.ref(driver)

        gone = asyncio.run(main())
        gc.collect()
        self.assertIsNone(gone())


if __name__ == "__main__":
    unittest.main()
