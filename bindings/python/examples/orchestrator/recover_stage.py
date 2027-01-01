# SPDX-License-Identifier: MIT

"""Recover an estate stage whose final switch reply is lost."""

from tempfile import TemporaryDirectory

from bigip_control import (
    Adaptor,
    Connection,
    Estate,
    InDoubtError,
    Providers,
    RestDriver,
    Stage,
    pool,
)
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


def set_ratio(authority, transaction):
    transaction.edit(pool(POOL)).members["web1:8443"].ratio = 6


def start_stage(drivers, journal, east, west):
    with Adaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
        estate = Estate(adaptor)
        stage = Stage("all", ["east-a", "west-a"])
        transaction = estate.transaction("checkout", stage)
        # Make the same change on the two devices, and prepare it. No device uses it at this time.
        transaction.edit_each(set_ratio)
        prepared = transaction.prepare()
        stage_id = prepared.id
        assert estate.status(stage_id).state == "prepared"
        assert east.ratio(POOL, MEMBER) == west.ratio(POOL, MEMBER) == 2

        # The west device applies its switch and loses the reply.
        # The west device does the switch, but its reply is lost.
        west.fault("PATCH", "/mgmt/tm/transaction/", True)
        try:
            prepared.commit()
        except InDoubtError:
            # The journal has the decision, and it tells which device is not sure.
            status = estate.status(stage_id)
            assert status.state == "decided" and status.decided
            assert status.participants == [
                ("east-a", "switched"),
                ("west-a", "in-doubt"),
            ]
            print("Journal: decided, west switch in doubt")
        else:
            raise AssertionError("The fixture must lose the reply")
    return stage_id


def recover_stage(drivers, journal, stage_id):
    with Adaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
        estate = Estate(adaptor)
        assert estate.status(stage_id).state == "decided"
        # Open the journal again, as another process does. The recovery reads the west device and
        # finds the change. It sends no second commit.
        [status] = estate.recover()
        assert status.id == stage_id and status.state == "committed"
        assert status.epoch == 2
        print("Recovered: committed")


def stop_stage(drivers, journal, east, west):
    with Adaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
        estate = Estate(adaptor)
        transaction = estate.transaction("checkout", Stage("stop", ["east-a", "west-a"]))
        transaction.edit_each(set_ratio)
        prepared = transaction.prepare()
        stage_id = prepared.id
        # Stop a stage before its decision. Each device drops the change and its locks.
        status = prepared.stop()
        assert status.id == stage_id and status.state == "aborted"
        assert not status.decided
    assert east.ratio(POOL, MEMBER) == west.ratio(POOL, MEMBER) == 2
    assert east.locks == west.locks == 0
    for device in (east, west):
        assert not any(method == "PATCH" and "/members/" in path for method, path in device.log)
    print("Stopped: aborted, original ratios")


def make_fixtures():
    east = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    west = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    drivers = {
        "east-a": RestDriver(Connection.exchange(east)),
        "west-a": RestDriver(Connection.exchange(west)),
    }
    return drivers, east, west


def main():
    # Make two devices in memory. First recover a stage, and then stop one.
    drivers, east, west = make_fixtures()
    with TemporaryDirectory() as journal:
        stage_id = start_stage(drivers, journal, east, west)
        commits = east.commits, west.commits
        recover_stage(drivers, journal, stage_id)
        assert (east.commits, west.commits) == commits
    assert east.ratio(POOL, MEMBER) == west.ratio(POOL, MEMBER) == 6

    drivers, east, west = make_fixtures()
    with TemporaryDirectory() as journal:
        stop_stage(drivers, journal, east, west)


if __name__ == "__main__":
    main()
