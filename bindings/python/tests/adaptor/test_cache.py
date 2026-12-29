# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Caches and lists of drivers: what a kept answer can serve, and what always reads the device."""

from __future__ import annotations

import asyncio
from datetime import UTC, datetime, timedelta

import pytest

from bigip_control import (
    Adaptor, AsyncAdaptor, CachedDriver, Connection, DriverList, RestDriver, TmshDriver, pool,
)
from bigip_control.errors import BigipError, InvalidError, StaleError
from bigip_control.model import ltm
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
HOUR = timedelta(hours=1)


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


@pytest.fixture
def lab() -> Lab:
    return Lab()


def open_with(driver):
    return Adaptor.open({"east-a": driver}).device("east-a")


def ratio(view) -> int:
    return view.get(ltm.Pool, POOL).members[WEB1].ratio


def change(device, value: int):
    tx = device.transaction()
    tx.edit(pool(POOL)).members["web1:8443"].ratio = value
    return tx


def test_a_kept_answer_serves_a_load(lab: Lab) -> None:
    device = open_with(CachedDriver(lab.rest(), HOUR))
    device.load(ltm.Pool)
    answered = datetime.now(UTC)
    lab.change_elsewhere(5)
    requests = lab.requests

    view = device.load(ltm.Pool)
    assert (lab.requests, ratio(view)) == (requests, 2)
    assert answered - timedelta(minutes=1) < view.read_at <= answered
    [cache] = device.caches()
    assert min(cache.entries, cache.bytes, cache.hits, cache.misses) > 0 and cache.writes == 0
    assert repr(cache).startswith("CacheStatus(entries=")

    # With no age the device answers, and the cache keeps the new answer.
    assert ratio(device.load(ltm.Pool, max_age=timedelta(0))) == 5
    assert ratio(device.load(ltm.Pool)) == 5
    lab.change_elsewhere(6)
    assert ratio(device.load(ltm.Pool, max_age=HOUR)) == 5
    device.clear_caches()
    assert device.caches()[0].entries == 0
    assert ratio(device.load(ltm.Pool)) == 6


def test_names_come_from_the_cache(lab: Lab) -> None:
    device = open_with(CachedDriver(lab.rest(), HOUR))
    assert device.names(ltm.Pool) == [pool(POOL)]
    requests = lab.requests
    assert device.names("ltm/pool") == [pool(POOL)]
    assert lab.requests == requests


def test_a_write_never_uses_a_kept_answer(lab: Lab) -> None:
    device = open_with(CachedDriver(lab.rest(), HOUR))
    kept = device.load(ltm.Pool)
    lab.change_elsewhere(5)
    assert ratio(device.load(ltm.Pool)) == 2

    # The value before the change is that of the device, and not the kept one.
    tx = change(device, 7)
    tx.load()
    assert "2" not in str(tx.preview().changes[0]["before"])
    with pytest.raises(StaleError) as changed:
        device.adopt([pool(POOL)], owner="shop", actor="ops", approval="CHG-1", expected=kept)
    assert changed.value.code == "bigip.adopt.changed"

    outcome = change(device, 7).commit()
    assert outcome.committed and ratio(device.load(ltm.Pool)) == 7

    # A revert finds a later change by another program, although the cache does not have it.
    lab.change_elsewhere(9)
    assert ratio(device.load(ltm.Pool)) == 7
    with pytest.raises(BigipError):
        outcome.revert()
    assert lab.device.ratio(POOL, WEB1) == 9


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


def test_a_recovery_reads_from_the_device(lab: Lab) -> None:
    exchange = LostReply(lab.device)
    adaptor = Adaptor.open({"east-a": CachedDriver(RestDriver(Connection.exchange(exchange)), HOUR)})
    device = adaptor.device("east-a")
    assert ratio(device.load(ltm.Pool)) == 2
    with pytest.raises(BigipError):
        change(device, 4).commit()
    assert not exchange.lose
    assert [run.state for run in adaptor.recover()] == ["committed"]
    assert device.caches()[0].writes == 0 and ratio(device.load(ltm.Pool)) == 4


def test_caches_and_lists_nest(lab: Lab) -> None:
    trees = [
        (CachedDriver(DriverList([lab.rest(), lab.tmsh()]), HOUR), 1),
        (DriverList((CachedDriver(lab.rest(), HOUR), lab.tmsh())), 1),
        (CachedDriver(DriverList([CachedDriver(lab.rest(), HOUR), CachedDriver(lab.tmsh(), HOUR)]), HOUR), 3),
        # A plain list, as before.
        ([CachedDriver(lab.rest(), HOUR), lab.tmsh()], 1),
    ]
    for value, (tree, caches) in enumerate(trees, start=10):
        device = open_with(tree)
        assert len(device.caches()) == caches
        device.load(ltm.Pool)
        assert change(device, value).commit().committed
        assert ratio(device.load(ltm.Pool)) == value


def test_a_name_belongs_to_a_real_driver(lab: Lab) -> None:
    device = open_with(CachedDriver(lab.rest(name="main"), HOUR))
    assert device.load(ltm.Pool).observation(pool(POOL)).source == "main"
    with pytest.raises(InvalidError) as same:
        open_with(DriverList([lab.rest(), lab.rest()]))
    assert same.value.code == "bigip.adaptor.drivers"
    assert open_with(DriverList([lab.rest(), lab.rest(name="spare")])).names(ltm.Pool)


def test_a_wrong_argument_is_an_error_of_python(lab: Lab) -> None:
    with pytest.raises(ValueError):
        CachedDriver(lab.rest(), HOUR, max_bytes=0)
    with pytest.raises(ValueError):
        CachedDriver(lab.rest(), timedelta(seconds=-1))
    with pytest.raises(TypeError):
        CachedDriver("rest", HOUR)
    with pytest.raises(TypeError):
        DriverList([lab.rest(), None])


def test_the_async_form_has_the_same_caches(lab: Lab) -> None:
    async def run() -> None:
        async with AsyncAdaptor.open({"east-a": CachedDriver(lab.rest(), HOUR)}) as adaptor:
            device = adaptor.device("east-a")
            assert await device.names(ltm.Pool) == [pool(POOL)]
            await device.load(ltm.Pool)
            await asyncio.to_thread(lab.change_elsewhere, 5)
            assert ratio(await device.load(ltm.Pool)) == 2
            assert device.caches()[0].hits > 0
            assert ratio(await device.load(ltm.Pool, max_age=timedelta(0))) == 5
            device.clear_caches()
            assert device.caches()[0].entries == 0

    asyncio.run(run())
