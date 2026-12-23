# SPDX-License-Identifier: MIT
"""Adoption: a claim in the journal, with no write, that blocks another owner."""

from __future__ import annotations

import asyncio
import tempfile
import unittest

from bigip_control import Adaptor, AsyncAdaptor, Claim, Connection, RestDriver, Providers, pool
from bigip_control.errors import ConflictError, InvalidError, NotFoundError, StaleError
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), ("/P/web2:8443", 1)])


def writes(device: FixtureDevice) -> int:
    return sum(1 for method, _ in device.log if method != "GET")


def adopt(east, owner: str = "shop", **extra) -> list[Claim]:
    return east.adopt([pool(POOL)], owner=owner, managed=["members"], actor="ops",
                      approval="CHG-1", **extra)


class AdoptTest(unittest.TestCase):
    def test_an_adoption_is_a_claim_in_the_journal_and_writes_nothing(self) -> None:
        device = fixture()
        with tempfile.TemporaryDirectory() as journal:
            east = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))},
                                providers=Providers.journal(journal)).device("east-a")
            review = east.load(keys=[pool(POOL)])
            [claim] = adopt(east, expected=review)
            self.assertEqual((claim.owner, claim.managed, claim.actor, claim.approval),
                             ("shop", ["members"], "ops", "CHG-1"))
            self.assertEqual(claim.key, pool(POOL))
            self.assertIsNotNone(claim.revision)
            later = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))},
                                 providers=Providers.journal(journal)).device("east-a")
            self.assertEqual(later.claims([pool(POOL)]), [claim])
        self.assertEqual(writes(device), 0)

    def test_a_claim_blocks_another_owner_until_it_is_relinquished(self) -> None:
        device = fixture()
        east = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a")
        adopt(east)
        for owner in (None, "billing"):
            tx = east.transaction(owner=owner)
            tx.edit(pool(POOL)).members["web1:8443"].ratio = 5
            tx.load()
            self.assertEqual([b.code for b in tx.preview().blockers], ["bigip.ownership.other"])
            with self.assertRaises(ConflictError) as raised:
                tx.commit()
            self.assertEqual(raised.exception.code, "bigip.ownership.other")
        with self.assertRaises(ConflictError):
            adopt(east, "billing")
        self.assertEqual(writes(device), 0)
        tx = east.transaction(owner="shop")
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 5
        self.assertTrue(tx.commit().committed)
        self.assertEqual(device.ratio(POOL, WEB1), 5)
        [gone] = east.relinquish([pool(POOL)], owner="shop", actor="ops", approval="CHG-2")
        self.assertEqual(gone.owner, "shop")
        self.assertEqual(east.claims([pool(POOL)]), [None])
        with self.assertRaises(NotFoundError):
            east.relinquish([pool(POOL)], owner="shop", actor="ops", approval="CHG-2")

    def test_the_list_of_fields_is_a_limit_until_a_reviewed_adoption(self) -> None:
        device = fixture()
        east = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a")
        adopt(east)
        tx = east.transaction(owner="shop")
        tx.converge(pool(POOL), {"load-balancing-mode": "ratio-member"}, managed=["load-balancing-mode"])
        tx.load()
        [blocker] = tx.preview().blockers
        self.assertEqual(blocker.code, "bigip.ownership.unmanaged")
        self.assertIn("load-balancing-mode", blocker.message)
        with self.assertRaises(ConflictError):
            tx.commit()
        self.assertEqual(writes(device), 0)
        wider = {"owner": "shop", "managed": ["members", "load-balancing-mode"], "actor": "ops", "approval": "CHG-2"}
        with self.assertRaises(InvalidError):
            east.adopt([pool(POOL)], **wider)
        east.adopt([pool(POOL)], expected=east.load(keys=[pool(POOL)]), **wider)
        tx = east.transaction(owner="shop")
        tx.converge(pool(POOL), {"load-balancing-mode": "ratio-member"}, managed=["load-balancing-mode"])
        self.assertTrue(tx.commit().committed)

    def test_an_adoption_needs_the_object_as_reviewed(self) -> None:
        device = fixture()
        east = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a")
        review = east.load(keys=[pool(POOL)])
        tx = east.transaction()
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 7
        tx.commit()
        with self.assertRaises(StaleError):
            adopt(east, expected=review)
        with self.assertRaises(NotFoundError):
            east.adopt([pool("/P/none")], owner="shop", actor="ops", approval="CHG-1")
        with self.assertRaises(InvalidError):
            east.adopt([pool(POOL)], owner="shop", actor="ops", approval="")

    def test_the_async_device_adopts(self) -> None:
        device = fixture()

        async def main() -> list[Claim]:
            adaptor = AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(device))})
            east = adaptor.device("east-a")
            claims = await east.adopt([pool(POOL)], owner="shop", actor="ops", approval="CHG-1")
            self.assertEqual(east.claims([pool(POOL)]), claims)
            return claims

        [claim] = asyncio.run(main())
        self.assertEqual(claim.owner, "shop")
        self.assertEqual(writes(device), 0)


if __name__ == "__main__":
    unittest.main()
