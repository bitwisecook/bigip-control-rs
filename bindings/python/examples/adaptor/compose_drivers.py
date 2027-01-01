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
    # Put two drivers for one device in a list. The rule "ordered" uses the first driver that can
    # do the read.
    wire = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    connection = Connection.fixture(wire)
    driver = ListDriver([TmshDriver(connection), RestDriver(connection)], rule="ordered")
    with Adaptor.open({"east": driver}) as adaptor:
        blocking_device = adaptor.device("east")
        key = blocking_device.key(Pool, POOL)
        # Load the pool. The observation tells which driver gave it.
        observation = blocking_device.load(keys=[key]).observation(key)
        assert observation is not None and observation.source == "tmsh"
    assert wire.commits == 0
    print("Ordered: tmsh supplied the pool")


async def read_kept() -> None:
    # Put a cache in front of a list. The cache keeps data for a maximum of 60 seconds.
    wire = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    rest = RestDriver(Connection.exchange(wire))
    driver = CachedDriver(ListDriver([rest], rule="ordered"), max_age=60)
    async with AsyncAdaptor.open({"east": driver}) as adaptor:
        async_device = adaptor.device("east")
        key = async_device.key(Pool, POOL)
        # Load the pool for the first time. The cache is empty, so this step reads from the
        # device.
        first = (await async_device.load_kept(keys=[key], max_age=30)).get(key)
        assert first is not None and first.members[MEMBER].ratio == 2

        # Simulate another writer. No transaction runs through this adaptor.
        wire.operator_edit(POOL, MEMBER, ratio=3)
        # Accept data with a maximum age of 30 seconds. The cache answers, so the ratio is the old
        # one.
        kept = (await async_device.load_kept(keys=[key], max_age=30)).get(key)
        # A normal load always reads from the device, so the ratio is the new one.
        fresh = (await async_device.load(keys=[key])).get(key)
        assert kept is not None and kept.members[MEMBER].ratio == 2
        assert fresh is not None and fresh.members[MEMBER].ratio == 3

        # The state of the cache shows that one read came from it.
        status = async_device.caches()[0]
        assert status.hits == 1
    assert wire.commits == 0
    print("Async: kept ratio 2, fresh ratio 3; zero commits")


if __name__ == "__main__":
    read_ordered()
    asyncio.run(read_kept())
