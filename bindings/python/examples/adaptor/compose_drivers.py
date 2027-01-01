# SPDX-License-Identifier: MIT

"""Compose drivers for one authority and choose the age of a read."""

import asyncio

from bigip_control import Connection, RestDriver, TmshDriver
from bigip_control.adaptor import Adaptor, AsyncAdaptor
from bigip_control.driver import CachedDriver, ListDriver
from bigip_control.model.ltm import Pool
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


def read_ordered() -> None:
    wire = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    connection = Connection.fixture(wire)
    driver = ListDriver([TmshDriver(connection), RestDriver(connection)], rule="ordered")
    with Adaptor.open({"east": driver}) as adaptor:
        blocking_device = adaptor.device("east")
        key = blocking_device.key(Pool, POOL)
        observation = blocking_device.load(keys=[key]).observation(key)
        assert observation is not None and observation.source == "tmsh"
    assert wire.commits == 0
    print("Ordered: tmsh supplied the pool")


async def read_kept() -> None:
    wire = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    rest = RestDriver(Connection.exchange(wire))
    driver = CachedDriver(ListDriver([rest], rule="ordered"), max_age=60)
    async with AsyncAdaptor.open({"east": driver}) as adaptor:
        async_device = adaptor.device("east")
        key = async_device.key(Pool, POOL)
        first = (await async_device.load_kept(keys=[key], max_age=30)).get(key)
        assert first is not None and first.members[MEMBER].ratio == 2

        # Simulate another writer. No transaction runs through this adaptor.
        wire.operator_edit(POOL, MEMBER, ratio=3)
        kept = (await async_device.load_kept(keys=[key], max_age=30)).get(key)
        fresh = (await async_device.load(keys=[key])).get(key)
        assert kept is not None and kept.members[MEMBER].ratio == 2
        assert fresh is not None and fresh.members[MEMBER].ratio == 3

        status = async_device.caches()[0]
        assert status.hits == 1
    assert wire.commits == 0
    print("Async: kept ratio 2, fresh ratio 3; zero commits")


if __name__ == "__main__":
    read_ordered()
    asyncio.run(read_kept())
