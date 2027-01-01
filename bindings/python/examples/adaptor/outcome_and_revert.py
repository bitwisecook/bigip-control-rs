# SPDX-License-Identifier: MIT

"""Distinguish a satisfied request from a commit, then revert owned changes."""

import asyncio

from bigip_control import Connection, RestDriver, pool
from bigip_control.adaptor import Adaptor, AsyncAdaptor, AsyncOutcome, CommitOutcome
from bigip_control.errors import InvalidError
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


# Put a new ratio in a draft. The request ID gives the change a name.
def change(device, request_id, ratio):
    tx = device.transaction(request_id)
    tx.edit(pool(POOL)).members["web1:8443"].ratio = ratio
    return tx


def revert_sync():
    fixture = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    with Adaptor.open({"east": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("east")
        # The member has the ratio 2 already. The commit sends no write, and its state is
        # "satisfied".
        satisfied: CommitOutcome = change(device, "sync-satisfied", 2).commit()
        assert not satisfied.committed and satisfied.attempt is None
        assert satisfied.run.status().state == "satisfied"
        try:
            # This run changed nothing, so it has nothing to take back.
            satisfied.revert()
        except InvalidError as error:
            assert error.code == "bigip.revert.not-owned"
        else:
            raise AssertionError("a satisfied run owns no change")

        # This commit changes the ratio, so the run owns the change.
        forward = change(device, "sync-forward", 6).commit()
        assert forward.committed and fixture.ratio(POOL, MEMBER) == 6
        # A revert is a new run. It writes the earlier value again.
        reverse = forward.revert()
        assert reverse.committed and reverse.run.id != forward.run.id
        assert fixture.ratio(POOL, MEMBER) == 2 and fixture.commits == 2
    print("Sync: satisfied, committed, reverted; ratio 2")


async def revert_async():
    fixture = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    async with AsyncAdaptor.open({"east": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("east")
        # The adaptor for asyncio has the same three steps.
        satisfied: AsyncOutcome = await change(device, "async-satisfied", 2).commit()
        assert not satisfied.committed and satisfied.attempt is None
        assert (await satisfied.run.status()).state == "satisfied"
        try:
            await satisfied.revert()
        except InvalidError as error:
            assert error.code == "bigip.revert.not-owned"
        else:
            raise AssertionError("a satisfied run owns no change")

        forward = await change(device, "async-forward", 6).commit()
        assert forward.committed and fixture.ratio(POOL, MEMBER) == 6
        reverse = await forward.revert()
        assert reverse.committed and reverse.run.id != forward.run.id
        assert fixture.ratio(POOL, MEMBER) == 2 and fixture.commits == 2
    print("Async: satisfied, committed, reverted; ratio 2")


if __name__ == "__main__":
    revert_sync()
    asyncio.run(revert_async())
