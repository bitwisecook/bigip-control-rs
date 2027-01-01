# SPDX-License-Identifier: MIT

"""Read and qualify a typed pool edit with both Python adaptors."""

import asyncio

from bigip_control import Connection, RestDriver, pool
from bigip_control.adaptor import Adaptor, AsyncAdaptor, AsyncDevice, Device, Preview, Transaction
from bigip_control.model.ltm import Pool
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


def read_sync(fixture):
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    with Adaptor.open(drivers) as adaptor:
        device: Device = adaptor.device("east")
        key = device.key(Pool, POOL)
        # Load the pool and look at the present ratio.
        view = device.load(keys=[key])
        observed = view.get(key)
        assert observed is not None and observed.members[MEMBER].ratio == 2

        tx: Transaction = device.transaction("sync-qualification")
        with tx:
            reads = len(fixture.log)
            # Put the new ratio in the draft. The preview is not ready, because the draft has no
            # state from the device.
            tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
            draft: Preview = tx.preview()
            assert draft.requirements and not draft.is_ready()
            assert len(fixture.log) == reads

            # Read the state for the draft. The preview is now ready.
            tx.load()
            reads = len(fixture.log)
            preview = tx.preview()
            assert preview.is_ready() and not preview.requirements
            assert len(fixture.log) == reads

            # Check the change with a new read of the device. This makes no run and sends no
            # write.
            qualified = tx.qualify()
            assert qualified.is_ready() and len(qualified.units) == 1
            assert len(fixture.log) > reads
            assert tx.run is None
    assert fixture.ratio(POOL, MEMBER) == 2 and fixture.commits == 0
    assert {method for method, _ in fixture.log} == {"GET"}
    print("Sync: qualified; zero commits")


async def read_async(fixture):
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    async with AsyncAdaptor.open(drivers) as adaptor:
        device: AsyncDevice = adaptor.device("east")
        key = device.key(Pool, POOL)
        view = await device.load(keys=[key])
        observed = view.get(key)
        assert observed is not None and observed.members[MEMBER].ratio == 2

        async with device.transaction("async-qualification") as tx:
            tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
            await tx.load()
            preview = tx.preview()
            # The adaptor for asyncio does the same checks.
            qualified = await tx.qualify()
            assert preview.is_ready() and qualified.is_ready()
    assert fixture.ratio(POOL, MEMBER) == 2 and fixture.commits == 0
    assert {method for method, _ in fixture.log} == {"GET"}
    print("Async: qualified; zero commits")


if __name__ == "__main__":
    read_sync(FixtureDevice.with_pool(POOL, [(MEMBER, 2)]))
    asyncio.run(read_async(FixtureDevice.with_pool(POOL, [(MEMBER, 2)])))
