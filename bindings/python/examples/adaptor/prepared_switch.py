# SPDX-License-Identifier: MIT

"""Prepare, switch and stop staged changes on two in-memory devices."""

import asyncio

from bigip_control import Adaptor, AsyncAdaptor, AsyncPrepared, Connection, Prepared, RestDriver, RunStatus, pool
from bigip_control.errors import CancelledError
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


def setup_fixture():
    # Make a pool and an access policy. The device is only in memory.
    device = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    device.add_portal("/P/portal")
    return device


def stage_edits(transaction, item, ratio, caption):
    # Change a pool member and the caption of a policy item. The device gets both at one time.
    transaction.edit(pool(POOL)).members["web1:8443"].ratio = ratio
    transaction.set(item, ["caption"], caption)
    # The locks stay for a maximum of 120 seconds after the preparation.
    transaction.set_hold_limit(120)


def switch_sync():
    fixture = setup_fixture()
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    with Adaptor.open(drivers) as adaptor:
        device = adaptor.device("east")
        item = device.key("apm/policy/policy-item", "/P/portal_ent")
        with device.transaction("sync-switch") as tx:
            stage_edits(tx, item, 7, "Begin")
            # The preparation puts the change on the device, but traffic does not use it. The
            # device has the locks, and the ratio is the old one.
            prepared: Prepared = tx.prepare()
            status: RunStatus = prepared.run.status()
            assert status.state == "prepared"
            assert fixture.ratio(POOL, MEMBER) == 2 and fixture.locks > 0
            # The switch puts the two changes into effect.
            outcome = prepared.commit()
            assert outcome.committed and outcome.run.id == status.id

        with device.transaction("sync-stop") as tx:
            stage_edits(tx, item, 3, "Again")
            # Prepare another change, and then stop it. The device drops the change and the locks.
            prepared = tx.prepare()
            stopped = prepared.stop()
            assert stopped.state == "stopped"
            assert isinstance(stopped.cause, CancelledError) and not stopped.cause.retryable()
    assert fixture.ratio(POOL, MEMBER) == 7 and fixture.locks == 0
    print("Sync: prepared, committed, stopped; ratio 7")


async def switch_async():
    fixture = setup_fixture()
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    async with AsyncAdaptor.open(drivers) as adaptor:
        device = adaptor.device("east")
        item = device.key("apm/policy/policy-item", "/P/portal_ent")
        async with device.transaction("async-switch") as tx:
            stage_edits(tx, item, 7, "Begin")
            # The adaptor for asyncio has the same steps.
            prepared: AsyncPrepared = await tx.prepare()
            status: RunStatus = await prepared.run.status()
            assert status.state == "prepared"
            assert fixture.ratio(POOL, MEMBER) == 2 and fixture.locks > 0
            outcome = await prepared.commit()
            assert outcome.committed and outcome.run.id == status.id

        async with device.transaction("async-stop") as tx:
            stage_edits(tx, item, 3, "Again")
            prepared = await tx.prepare()
            stopped = await prepared.stop()
            assert stopped.state == "stopped"
            assert isinstance(stopped.cause, CancelledError) and not stopped.cause.retryable()
    assert fixture.ratio(POOL, MEMBER) == 7 and fixture.locks == 0
    print("Async: prepared, committed, stopped; ratio 7")


if __name__ == "__main__":
    switch_sync()
    asyncio.run(switch_async())
