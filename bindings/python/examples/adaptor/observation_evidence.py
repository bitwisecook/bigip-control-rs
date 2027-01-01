# SPDX-License-Identifier: MIT

"""Distinguish a known value, an unread field and a confirmed absent pool."""

import asyncio
from threading import get_ident

from bigip_control import (
    Adaptor, AsyncAdaptor, Connection, FieldState, Key, Observation, Place, RestDriver, View,
)
from bigip_control.errors import NotLoadedError, UnsupportedError
from bigip_control.model.ltm import Pool
from bigip_control.transport.fixture import FixtureDevice

PRESENT = "/P/checkout"
ABSENT = "/P/retired"


# This source tells three different facts: a known value, an unread field, and an absent object.
class Evidence:
    name = "fixture"

    def __init__(self):
        self.thread = None

    def observe(self, keys):
        self.thread = get_ident()
        facts = []
        for key in keys:
            if key.name == ABSENT:
                record = Observation(key, source=self.name, presence="absent")
            else:
                record = Observation(key, source=self.name, revision=3, complete=False)
                record.set("description", FieldState.explicit("Checkout pool"))
                record.set("monitor", FieldState.unread("not part of this fixture read"))
            facts.append(record)
        return facts


# This source does the same for asyncio. It runs on the event loop of the program.
class AsyncEvidence:
    name = "fixture"

    def __init__(self):
        self.evidence = Evidence()
        self.loop = None

    async def observe(self, keys):
        self.loop = asyncio.get_running_loop()
        await asyncio.sleep(0)
        return self.evidence.observe(keys)


def inspect_fields(view: View, present: Key[Pool]):
    observed = view.get(present)
    assert observed is not None
    record = view.observation(present)
    assert record is not None and record.revision == 3
    assert record.field("description").state == "known"
    assert record.field("monitor").state == "unread"
    assert observed.description == "Checkout pool"
    try:
        # The source did not read this field, so a typed read gives an error.
        _ = observed.monitor
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-readable"
    else:
        raise AssertionError("an explicitly unread field cannot produce a typed value")
    try:
        # The source did not tell about this field at all. That is a different error.
        _ = observed.load_balancing_mode
    except NotLoadedError:
        pass
    else:
        raise AssertionError("an omitted field cannot produce a typed value")


def inspect_absence(view: View, absent: Key[Pool]):
    # The source confirmed that this pool is absent. This is not the same as "not read".
    assert view.get(absent) is None
    missing: Observation | None = view.observation(absent)
    assert missing is not None and missing.presence == "absent"


def read_on_caller_thread():
    # Open an adaptor on a device that is only in memory. It gets no request in this example.
    fixture = FixtureDevice.with_pool(PRESENT, [("/P/test:80", 1)])
    with Adaptor.open({"site": RestDriver(Connection.exchange(fixture))}) as adaptor:
        try:
            # An adaptor without asyncio refuses an asyncio source.
            adaptor.add_source("site", AsyncEvidence())
        except UnsupportedError as error:
            assert error.code == "bigip.call.async-in-sync"
        else:
            raise AssertionError("This adaptor requires a synchronous observation source")

        evidence = Evidence()
        # Ask for the source to run on the thread of the caller.
        adaptor.add_source("site", evidence, place=Place.CALLER)
        device = adaptor.device("site")
        present = device.key(Pool, PRESENT)
        absent = device.key(Pool, ABSENT)
        view = device.load(keys=[present, absent])
        inspect_fields(view, present)
        inspect_absence(view, absent)
        assert evidence.thread == get_ident()
        assert not fixture.log
    print("Description known, monitor unread, retired pool absent")


async def read_on_event_loop():
    fixture = FixtureDevice.with_pool(PRESENT, [("/P/test:80", 1)])
    async with AsyncAdaptor.open({"site": RestDriver(Connection.exchange(fixture))}) as adaptor:
        # The asyncio adaptor accepts the source and runs it on its event loop.
        source = AsyncEvidence()
        adaptor.add_source("site", source, place=Place.ANY)
        device = adaptor.device("site")
        present = device.key(Pool, PRESENT)
        absent = device.key(Pool, ABSENT)
        view = await device.load(keys=[present, absent])
        inspect_fields(view, present)
        inspect_absence(view, absent)
        assert source.loop is asyncio.get_running_loop()
        assert not fixture.log
    print("Async source: calling event loop, zero device requests")


if __name__ == "__main__":
    read_on_caller_thread()
    asyncio.run(read_on_event_loop())
