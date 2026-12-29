# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Caches and lists of drivers: what a kept answer can serve, and what always reads the device."""

from __future__ import annotations

import asyncio
from datetime import UTC, datetime, timedelta
from functools import partial
import unittest

from bigip_control import (
    Adaptor, AsyncAdaptor, Connection, Estate, RestDriver, TmshDriver, pool,
)
from bigip_control.driver import CachedDriver, ListDriver
from bigip_control.errors import BigipError, InvalidError, StaleError
from bigip_control.model import ltm
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
HOUR = 3600
cached = partial(CachedDriver, max_age=HOUR)
ordered = partial(ListDriver, rule="ordered")


class Lab:
    def __init__(self) -> None:
        self.device = FixtureDevice.with_pool(POOL, [(WEB1, 2)])

    @property
    def requests(self) -> int:
        return len(self.device.log)

    def rest(self, **options) -> RestDriver:
        return RestDriver(Connection.exchange(self.device), **options)

    def tmsh(self) -> TmshDriver:
        return TmshDriver(Connection.fixture(self.device))

    def change_elsewhere(self, value: int) -> None:
        """A change by another program, which the caches of this one do not see."""
        assert change(open_with(self.tmsh()), value).commit().committed


def open_with(driver):
    return Adaptor.open({"east-a": driver}).device("east-a")


def ratio(view) -> int:
    return view.get(ltm.Pool, POOL).members[WEB1].ratio


def change(device, value: int):
    tx = device.transaction()
    tx.edit(pool(POOL)).members["web1:8443"].ratio = value
    return tx


class LostReply:
    """Gives each request to the device, and loses the reply of the switch."""

    def __init__(self, device: FixtureDevice) -> None:
        self.device, self.lose = device, True

    def send(self, request):
        answer = self.device.send(request)
        if self.lose and request.method == "PATCH" and "/tm/transaction/" in request.target:
            self.lose = False
            raise ConnectionError("the reply is lost")
        return answer


class CacheTest(unittest.TestCase):
    def test_a_kept_answer_serves_a_load(self) -> None:
        lab = Lab()
        device = open_with(cached(lab.rest()))
        device.load_kept(ltm.Pool, max_age=HOUR)
        answered = datetime.now(UTC)
        lab.change_elsewhere(5)
        requests = lab.requests

        view = device.load_kept(ltm.Pool, max_age=HOUR)
        self.assertEqual((lab.requests, ratio(view)), (requests, 2))
        self.assertTrue(answered - timedelta(minutes=1) < view.read_at <= answered)
        [cache] = device.caches()
        self.assertTrue(min(cache.entries, cache.bytes, cache.hits, cache.misses) > 0)
        self.assertEqual(cache.writes, 0)
        self.assertTrue(repr(cache).startswith("CacheStatus(entries="))

        # The device answers a load without an age, and the cache keeps the new answer.
        self.assertEqual(ratio(device.load(ltm.Pool)), 5)
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 5)
        lab.change_elsewhere(6)
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 5)
        device.clear_caches()
        self.assertEqual(device.caches()[0].entries, 0)
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 6)

    def test_an_estate_load_without_an_age_is_fresh(self) -> None:
        lab = Lab()
        adaptor = Adaptor.open({"east-a": cached(lab.rest())})
        estate = Estate(adaptor)
        self.assertEqual(ratio(estate.load_kept(ltm.Pool, max_age=HOUR)["east-a"]), 2)
        lab.change_elsewhere(5)
        self.assertEqual(ratio(estate.load_kept(ltm.Pool, max_age=HOUR)["east-a"]), 2)
        self.assertEqual(ratio(estate.load(ltm.Pool)["east-a"]), 5)
        with self.assertRaises(ValueError):
            estate.load_kept(ltm.Pool, max_age=-1)

    def test_names_come_from_the_cache(self) -> None:
        lab = Lab()
        device = open_with(cached(lab.rest()))
        self.assertEqual(device.names_kept(ltm.Pool, max_age=HOUR), [pool(POOL)])
        requests = lab.requests
        self.assertEqual(device.names_kept("ltm/pool", max_age=HOUR), [pool(POOL)])
        self.assertEqual(lab.requests, requests)
        self.assertEqual(device.names(ltm.Pool), [pool(POOL)])
        self.assertTrue(lab.requests > requests)

    def test_a_write_never_uses_a_kept_answer(self) -> None:
        lab = Lab()
        device = open_with(cached(lab.rest()))
        kept = device.load_kept(ltm.Pool, max_age=HOUR)
        lab.change_elsewhere(5)
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 2)

        # The value before the change is that of the device, and not the kept one.
        tx = change(device, 7)
        tx.load()
        self.assertTrue("2" not in str(tx.preview().changes[0]["before"]))
        with self.assertRaises(StaleError) as changed:
            device.adopt([pool(POOL)], owner="shop", actor="ops", approval="CHG-1", expected=kept)
        self.assertEqual(changed.exception.code, "bigip.adopt.changed")

        outcome = change(device, 7).commit()
        self.assertTrue(outcome.committed)
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 7)

        # A revert finds a later change by another program, although the cache does not have it.
        lab.change_elsewhere(9)
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 7)
        with self.assertRaises(BigipError):
            outcome.revert()
        self.assertEqual(lab.device.ratio(POOL, WEB1), 9)

    def test_a_recovery_reads_from_the_device(self) -> None:
        lab = Lab()
        exchange = LostReply(lab.device)
        adaptor = Adaptor.open({"east-a": cached(RestDriver(Connection.exchange(exchange)))})
        device = adaptor.device("east-a")
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 2)
        with self.assertRaises(BigipError):
            change(device, 4).commit()
        self.assertTrue(not exchange.lose)
        self.assertEqual([run.state for run in adaptor.recover()], ["committed"])
        self.assertEqual(device.caches()[0].writes, 0)
        self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), 4)

    def test_caches_and_lists_nest(self) -> None:
        lab = Lab()
        trees = [
            (cached(ordered([lab.rest(), lab.tmsh()])), 1),
            (ordered((cached(lab.rest()), lab.tmsh())), 1),
            (cached(ordered([cached(lab.rest()), cached(lab.tmsh())])), 3),
            # A plain list, as before.
            ([cached(lab.rest()), lab.tmsh()], 1),
        ]
        for value, (tree, caches) in enumerate(trees, start=10):
            device = open_with(tree)
            self.assertEqual(len(device.caches()), caches)
            device.load_kept(ltm.Pool, max_age=HOUR)
            self.assertTrue(change(device, value).commit().committed)
            self.assertEqual(ratio(device.load_kept(ltm.Pool, max_age=HOUR)), value)

    def test_a_name_belongs_to_a_real_driver(self) -> None:
        lab = Lab()
        device = open_with(cached(lab.rest(name="main")))
        self.assertEqual(device.load_kept(ltm.Pool, max_age=HOUR).observation(pool(POOL)).source, "main")
        with self.assertRaises(InvalidError) as same:
            open_with(ordered([lab.rest(), lab.rest()]))
        self.assertEqual(same.exception.code, "bigip.adaptor.drivers")
        self.assertTrue(open_with(ordered([lab.rest(), lab.rest(name="spare")])).names(ltm.Pool))

    def test_the_async_form_has_the_same_caches(self) -> None:
        lab = Lab()

        async def run() -> None:
            async with AsyncAdaptor.open({"east-a": cached(lab.rest())}) as adaptor:
                device = adaptor.device("east-a")
                self.assertEqual(await device.names_kept(ltm.Pool, max_age=HOUR), [pool(POOL)])
                await device.load_kept(ltm.Pool, max_age=HOUR)
                await asyncio.to_thread(lab.change_elsewhere, 5)
                self.assertEqual(ratio(await device.load_kept(ltm.Pool, max_age=HOUR)), 2)
                self.assertTrue(device.caches()[0].hits > 0)
                self.assertEqual(ratio(await device.load(ltm.Pool)), 5)
                device.clear_caches()
                self.assertEqual(device.caches()[0].entries, 0)

        asyncio.run(run())


if __name__ == "__main__":
    unittest.main()
