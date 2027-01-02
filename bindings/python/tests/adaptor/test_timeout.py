# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""A limit on a sync wait: ``timeout=`` ends the wait with ``TimeoutError``, never the run."""

import threading
import time
import unittest
from collections.abc import Callable

from bigip_control import (
    Adaptor,
    BigipError,
    Place,
    Connection,
    Estate,
    Providers,
    RestDriver,
    Stage,
    Transaction,
    UnsupportedError,
    pool,
)
from bigip_control import transport
from bigip_control.transport import Request, Response
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 1)])


class SlowDriver(transport.Exchange):
    """A driver that waits before each write, or before each request."""

    def __init__(self, device: FixtureDevice, pause: float, reads: bool = False) -> None:
        self.device = device
        self.pause = pause
        self.reads = reads

    def send(self, request: Request) -> Response:
        if self.reads or request.method != "GET":
            time.sleep(self.pause)
        return self.device.send(request)


class HeldDriver(transport.Exchange):
    """A driver that holds each write until the test releases it, so a limit
    passes after the admission and before the first write."""

    def __init__(self, device: FixtureDevice) -> None:
        self.device = device
        self.release = threading.Event()
        self.held = threading.Event()

    def send(self, request: Request) -> Response:
        if request.method != "GET":
            self.held.set()
            self.release.wait(30)
        return self.device.send(request)


def ratio(device: FixtureDevice) -> int:
    value = device.ratio(POOL, WEB1)
    assert value is not None
    return value


def ratio_of_six(_authority: str, tx: Transaction) -> None:
    tx.edit(pool(POOL)).members["web1:8443"].ratio = 6


def wait_for(read: Callable[[], str], done: Callable[[str], bool]) -> str:
    deadline = time.monotonic() + 20
    while not done(value := read()):
        assert time.monotonic() < deadline, value
        time.sleep(0.05)
    return value


class TimeoutTest(unittest.TestCase):
    def test_a_limit_ends_the_wait_and_the_run_continues(self) -> None:
        device = fixture()
        driver = HeldDriver(device)
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(driver))})
        tx = adaptor.device("east-a").transaction("late-1")
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
        with self.assertRaises(TimeoutError) as raised:
            tx.commit(timeout=3)
        self.assertNotIsInstance(raised.exception, BigipError)
        self.assertTrue(driver.held.is_set(), "the run was admitted and holds a write")
        self.assertEqual(ratio(device), 2)
        driver.release.set()
        deadline = time.monotonic() + 5
        while ratio(device) != 6 and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertEqual(ratio(device), 6, "the run continues after the wait ends")
        run = tx.run
        assert run is not None
        self.assertEqual(raised.exception.run.id, run.id)  # type: ignore[attr-defined]
        self.assertTrue(run.outcome(timeout=5).committed)
        self.assertEqual(device.commits, 1)

    def test_a_submit_again_after_the_limit_finds_the_same_run(self) -> None:
        device = fixture()
        driver = HeldDriver(device)
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(driver))})
        tx = adaptor.device("east-a").transaction("late-2")
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 7
        with self.assertRaises(TimeoutError):
            tx.commit(timeout=3)
        self.assertTrue(driver.held.is_set())
        again = adaptor.device("east-a").transaction("late-2")
        again.edit(pool(POOL)).members["web1:8443"].ratio = 7
        resubmitted = again.submit(timeout=5)
        run = tx.run
        assert run is not None
        self.assertEqual(resubmitted.id, run.id)
        driver.release.set()
        self.assertTrue(resubmitted.outcome(timeout=5).committed)
        self.assertEqual(device.commits, 1)

    def test_a_request_id_finds_a_preparation_that_reached_its_limit(self) -> None:
        device = fixture()
        device.add_portal("/P/portal")
        driver = HeldDriver(device)
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(driver))}, providers=Providers.in_memory()
        )
        east = adaptor.device("east-a")
        tx = east.transaction("late-3")
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
        tx.set(east.key("apm/policy/policy-item", "/P/portal_ent"), ["caption"], "Begin")
        with self.assertRaises(TimeoutError) as raised:
            tx.prepare(timeout=3)
        self.assertIsNone(raised.exception.run)  # type: ignore[attr-defined]
        self.assertTrue(driver.held.is_set())
        run = adaptor.run_for_request("late-3")
        driver.release.set()
        state = wait_for(lambda: run.stop().state, lambda state: state != "admitted")
        self.assertIn(state, ("stopped", "not-committed"))
        adaptor.recover()
        self.assertEqual((ratio(device), device.locks), (2, 0))

    def test_recover_aborts_a_stage_that_reached_its_limit_in_prepare(self) -> None:
        device = fixture()
        driver = HeldDriver(device)
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(driver))}, providers=Providers.in_memory()
        )
        estate = Estate(adaptor)
        stage = estate.transaction("late", Stage("one", ["east-a"]))
        stage.edit_each(ratio_of_six)
        with self.assertRaises(TimeoutError):
            stage.prepare(timeout=3)
        self.assertTrue(driver.held.is_set())
        # The worker still has the draft, and the ID answers.
        self.assertEqual(estate.status(stage.id).state, "preparing")
        driver.release.set()
        wait_for(lambda: [estate.recover(), estate.status(stage.id).state][1], lambda state: state == "aborted")
        self.assertEqual((ratio(device), device.locks), (2, 0))

    def test_a_limit_after_the_decision_ends_the_wait_and_the_stage_continues(self) -> None:
        device = fixture()
        driver = HeldDriver(device)
        driver.release.set()
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(driver))}, providers=Providers.in_memory()
        )
        estate = Estate(adaptor)
        stage = estate.transaction("late", Stage("two", ["east-a"]))
        stage.edit_each(ratio_of_six)
        prepared = stage.prepare()
        driver.release.clear()
        driver.held.clear()
        with self.assertRaises(TimeoutError):
            prepared.commit(timeout=3)
        self.assertTrue(driver.held.is_set())
        self.assertTrue(estate.status(stage.id).decided)
        driver.release.set()
        wait_for(lambda: estate.status(stage.id).state, lambda state: state == "committed")
        self.assertEqual((ratio(device), device.locks), (6, 0))

    def test_a_limit_on_a_read_ends_it(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(SlowDriver(device, 0.3, reads=True)))})
        with self.assertRaises(TimeoutError) as raised:
            adaptor.device("east-a").load(keys=[pool(POOL)], timeout=0.05)
        self.assertIsNone(raised.exception.run)  # type: ignore[attr-defined]
        view = adaptor.device("east-a").load(keys=[pool(POOL)], timeout=5)
        self.assertEqual(len(view), 1)

    def test_a_wide_limit_gives_the_same_outcome_as_none(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        tx = adaptor.device("east-a").transaction()
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 4
        tx.load(timeout=5)
        self.assertTrue(tx.qualify(timeout=5).is_ready())
        outcome = tx.commit(timeout=5)
        self.assertTrue(outcome.committed)
        self.assertTrue(outcome.revert(timeout=5).committed)
        self.assertEqual(ratio(device), 2)
        self.assertEqual(adaptor.recover(timeout=5), [])

    def test_a_limit_is_a_number_of_seconds(self) -> None:
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
        with self.assertRaises(ValueError):
            adaptor.device("east-a").load(keys=[pool(POOL)], timeout=-1)

    def test_a_source_of_the_caller_place_refuses_a_limit(self) -> None:
        class CallerSource:
            name = "caller"

            def observe(self, keys: list[object]) -> list[object]:
                return []

        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
        adaptor.add_source("east-a", CallerSource(), place=Place.CALLER)
        with self.assertRaises(UnsupportedError) as raised:
            adaptor.device("east-a").load(keys=[pool(POOL)], timeout=5)
        self.assertEqual(raised.exception.code, "bigip.wait.caller-place")
        adaptor.device("east-a").load(keys=[pool(POOL)])


if __name__ == "__main__":
    unittest.main()
