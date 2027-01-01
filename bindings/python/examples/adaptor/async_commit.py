# SPDX-License-Identifier: MIT

"""Cancel a commit wait after admission, using only an in-memory device."""

import asyncio
from tempfile import TemporaryDirectory

from bigip_control import AsyncAdaptor, Connection, Providers, RestDriver, pool
from bigip_control.transport import Exchange
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


# This carrier holds the first write, so that the program can cancel its wait at that time.
class PauseFirstWrite(Exchange):
    def __init__(self, device):
        self.device = device
        self.writing = asyncio.Event()
        self.release = asyncio.Event()

    async def send(self, request):
        if request.method != "GET" and not self.writing.is_set():
            self.writing.set()
            await self.release.wait()
        return self.device.send(request)


async def main():
    # Make a pool with one member. Its ratio is 2. The device is only in memory.
    device = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    driver = PauseFirstWrite(device)
    # Keep a journal on the disk. It records the run before the device gets a write.
    with TemporaryDirectory() as journal:
        async with AsyncAdaptor.open(
            {"east": RestDriver(Connection.exchange(driver))},
            providers=Providers.journal(journal),
        ) as adaptor:
            async with adaptor.device("east").transaction("checkout-ratio") as tx:
                # Put the new ratio in the draft. This line sends nothing.
                tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
                # Start the commit as a task. The program then has a wait that it can cancel.
                waiter = asyncio.ensure_future(tx.commit())
                try:
                    # The fixture pauses the first write, after admission.
                    await asyncio.wait_for(driver.writing.wait(), timeout=10)
                    assert tx.run is not None
                    # Cancel the wait. This does not stop the run, because the journal already has
                    # it.
                    waiter.cancel()
                    try:
                        await waiter
                    except asyncio.CancelledError:
                        print("Commit wait cancelled")
                finally:
                    # Let the write go to the device.
                    driver.release.set()

                # Use the same run to get the result. Do not start the change again.
                run = tx.run
                assert run is not None
                outcome = await run.outcome()
                assert outcome.committed
                status = await run.status()
                print(f"Same run: {status.state}")

    # The device has the new ratio, and it got one commit only.
    assert device.ratio(POOL, MEMBER) == 6 and device.commits == 1


if __name__ == "__main__":
    asyncio.run(main())
