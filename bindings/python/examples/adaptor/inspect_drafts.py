# SPDX-License-Identifier: MIT

"""Check ownership and an unresolved value before submitting a draft."""

import argparse
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, Claim, Connection, Key, Pending, Providers, RestDriver, pool
from bigip_control.errors import BigipError, ConflictError
from bigip_control.model.ltm import Pool
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER = "/P/web1:8443"


def check_claim() -> None:
    fixture = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    key: Key[Pool] = pool(POOL)
    with TemporaryDirectory() as journal:
        providers = Providers.journal(journal)
        with Adaptor.open(drivers, providers) as adaptor:
            device = adaptor.device("east")
            baseline = device.load(keys=[key])
            claim: Claim
            claim, = device.adopt([key], owner="payments", managed=["members"], actor="ops",
                                  approval="fixture-1", expected=baseline)
            assert claim.key == key and claim.revision is not None
            assert (claim.owner, claim.managed, claim.approval) == ("payments", ["members"], "fixture-1")
            print(f"Claim: {claim.owner} owns the {claim.managed[0]} scope")

        with Adaptor.open(drivers, providers) as adaptor:
            device = adaptor.device("east")
            assert device.claims([key]) == [claim]
            draft = device.transaction("billing-ratio", owner="billing")
            draft.edit(key).members["web1:8443"].ratio = 6
            draft.load()
            assert [blocker.code for blocker in draft.preview().blockers] == ["bigip.ownership.other"]
            try:
                draft.commit()
            except ConflictError as error:
                assert error.code == "bigip.ownership.other"
                print(f"Conflicting owner refused: {error.code}")
            else:
                raise AssertionError("Expected the ownership claim to block the draft")
            device.relinquish([key], owner="payments", actor="ops", approval="fixture-2")
            assert device.claims([key]) == [None] and device.load(keys=[key]).get(key) is not None
            print("Relinquished: claim removed; pool still present")
    assert fixture.ratio(POOL, MEMBER) == 2 and fixture.commits == 0
    assert all(method == "GET" for method, _ in fixture.log)


def check_pending() -> None:
    fixture = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    drivers = {"east": RestDriver(Connection.exchange(fixture))}
    with Adaptor.open(drivers) as adaptor:
        device = adaptor.device("east")
        key: Key[Pool] = pool(POOL)
        assert key == device.key(Pool, POOL)
        assert not fixture.log
        print(f"Key: {key.name}; no device request")

        waiting = device.transaction("description")
        pending = Pending("reviewed service description")
        waiting.converge(key, {"description": pending})
        waiting.load()
        assert waiting.preview().changes[0]["classification"] == "pending"
        try:
            waiting.qualify()
        except BigipError as error:
            assert error.code == "bigip.preview.pending" and waiting.run is None
            print(f"Waiting for {pending.source}: {error.code}")
        else:
            raise AssertionError("Expected the pending value to block qualification")

        ready = device.transaction("description")
        ready.converge(key, {"description": "Checkout service"})
        ready.load()
        assert ready.qualify().is_ready() and ready.run is None
        print("Concrete value: ready to submit")
    assert fixture.commits == 0 and all(method == "GET" for method, _ in fixture.log)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pending", action="store_true", help="qualify a draft before and after the value is available")
    if parser.parse_args().pending:
        check_pending()
    else:
        check_claim()
