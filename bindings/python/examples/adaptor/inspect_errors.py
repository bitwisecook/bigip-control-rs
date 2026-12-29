# SPDX-License-Identifier: MIT

"""Inspect checked-operation failures on local fixtures."""

from tempfile import TemporaryDirectory

from bigip_control import Adaptor, Connection, Estate, Providers, RestDriver, Stage, pool
from bigip_control.errors import (
    BigipError, InDoubtError, LastAttempt, PartialError, RunRef, StaleError,
)
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"


def fixtures(*authorities):
    devices = {
        name: FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 1)])
        for name in authorities
    }
    drivers = {
        name: RestDriver(Connection.exchange(device))
        for name, device in devices.items()
    }
    return drivers, devices


def edit_ratio(authority, transaction):
    transaction.edit(pool(POOL)).members["web1:8443"].ratio = 6


def inspect_stale():
    drivers, devices = fixtures("east")
    device = devices["east"]
    with Adaptor.open(drivers) as adaptor:
        transaction = adaptor.device("east").transaction("update-ratio")
        edit_ratio("east", transaction)
        transaction.load()
        device.operator_edit(POOL, WEB2, ratio=3)
        try:
            transaction.qualify()
        except StaleError as error:
            assert isinstance(error, BigipError)
            assert error.code == "bigip.preview.changed"
            assert error.retry == "refresh"
            assert not error.retryable()
            print(f"Stale: {error.code}, {error.retry}")
        else:
            raise AssertionError("The baseline changed")
    assert all(method == "GET" for method, _ in device.log)


def inspect_uncertainty():
    drivers, devices = fixtures("east")
    device = devices["east"]
    with TemporaryDirectory() as journal:
        with Adaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
            transaction = adaptor.device("east").transaction("interrupted-ratio")
            edit_ratio("east", transaction)
            device.fault("PATCH", "/mgmt/tm/transaction/", True)
            try:
                transaction.commit()
            except InDoubtError as error:
                attempt: LastAttempt = error.last_attempt
                ref: RunRef = error.run
                assert attempt.delivery == "maybe-delivered"
                assert error.retry == "inspect-attempt"
                assert not error.retryable()
            else:
                raise AssertionError("The fixture dropped the commit reply")
        assert device.commits == 1
        with Adaptor.open(drivers, providers=Providers.journal(journal)) as adaptor:
            assert adaptor.run(ref.id).outcome().committed
        assert device.commits == 1 and device.ratio(POOL, WEB1) == 6
        print(f"Uncertain: {attempt.delivery}, one verified commit")


def inspect_partial():
    drivers, devices = fixtures("east", "west")
    with Adaptor.open(drivers) as adaptor:
        estate = Estate(adaptor)
        transaction = estate.transaction("checkout", Stage("all", ["east", "west"]))
        transaction.policy = "hold"
        transaction.edit_each(edit_ratio)
        prepared = transaction.prepare()
        stage_id = prepared.id
        for _ in range(8):
            devices["west"].fault("PATCH", "/mgmt/tm/transaction/", False)
        try:
            prepared.commit()
        except PartialError as error:
            assert error.code == "bigip.estate.partial"
            outcomes = dict(error.outcomes)
            assert outcomes["east"] is None
            west_error = outcomes["west"]
            assert isinstance(west_error, BigipError)
            assert west_error.delivery == "not-sent"
            assert not error.retryable()
            status = estate.status(stage_id)
            assert status.state == "partial"
        else:
            raise AssertionError("The west fixture refused its switch")
    assert devices["east"].ratio(POOL, WEB1) == 6
    assert devices["west"].ratio(POOL, WEB1) == 2
    print("Partial: east 6, west 2")


if __name__ == "__main__":
    inspect_stale()
    inspect_uncertainty()
    inspect_partial()
