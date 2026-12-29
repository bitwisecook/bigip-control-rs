# SPDX-License-Identifier: MIT

"""Cancel a commit wait after admission, using only an in-memory device."""

import asyncio
from tempfile import TemporaryDirectory

from bigip_control import AsyncAdaptor, Connection, Providers, RestDriver, pool
from bigip_control.transport import Exchange
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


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
    device = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    driver = PauseFirstWrite(device)
    with TemporaryDirectory() as journal:
        async with AsyncAdaptor.open(
            {"east": RestDriver(Connection.exchange(driver))},
            providers=Providers.journal(journal),
        ) as adaptor:
            async with adaptor.device("east").transaction("checkout-ratio") as tx:
                tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
                waiter = asyncio.ensure_future(tx.commit())
                try:
                    # The fixture pauses the first write, after admission.
                    await asyncio.wait_for(driver.writing.wait(), timeout=10)
                    assert tx.run is not None
                    waiter.cancel()
                    try:
                        await waiter
                    except asyncio.CancelledError:
                        print("Commit wait cancelled")
                finally:
                    driver.release.set()

                run = tx.run
                assert run is not None
                outcome = await run.outcome()
                assert outcome.committed
                status = await run.status()
                print(f"Same run: {status.state}")

    assert device.ratio(POOL, MEMBER) == 6 and device.commits == 1


if __name__ == "__main__":
    asyncio.run(main())
