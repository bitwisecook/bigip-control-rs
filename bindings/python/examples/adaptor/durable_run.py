# SPDX-License-Identifier: MIT

"""Reopen a pool update's journal using either Python run handle."""

import asyncio
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, AsyncAdaptor, Connection, Providers, RestDriver, pool
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"
REQUEST = "checkout-ratio"


def change_pool(drivers, journal):
    with Adaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
        # Give the change a request ID. A later process can find the run with it.
        with adaptor.device("east").transaction(REQUEST) as tx:
            # Put the new ratio in the draft, and submit it. The journal has the run before the
            # device gets a write.
            tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
            run = tx.submit()
            run_id = run.id
            assert run.outcome().committed
    return run_id


def reopen_sync(drivers, journal, run_id):
    with Adaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
        # Open the journal again, as a new process does. Find the run with its own ID or with the
        # request ID.
        run = adaptor.run(run_id)
        assert adaptor.run_for_request(REQUEST).id == run_id
        # Read the state from the journal. This does not send the change again.
        status = run.status()
        assert status.id == run_id and status.state == "committed"
        outcome = run.outcome(timeout=10)
        assert outcome.committed
        print(f"Sync: {status.state}")


async def reopen_async(drivers, journal, run_id):
    async with AsyncAdaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
        # The adaptor for asyncio reads the same journal and gives the same result.
        run = await adaptor.run(run_id)
        status = await run.status()
        assert status.id == run_id and status.state == "committed"
        async with asyncio.timeout(10):
            outcome = await run.outcome()
        assert outcome.committed
        print(f"Async: {status.state}")


def main():
    # Make a pool with one member. Its ratio is 2. The device is only in memory.
    device = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    drivers = {"east": RestDriver(Connection.exchange(device))}
    with TemporaryDirectory() as journal:
        # Change the pool one time. Then read the result of the run two times.
        run_id = change_pool(drivers, journal)
        reopen_sync(drivers, journal, run_id)
        asyncio.run(reopen_async(drivers, journal, run_id))
    # The device has the new ratio, and it got one commit only.
    assert device.ratio(POOL, MEMBER) == 6 and device.commits == 1


if __name__ == "__main__":
    main()
