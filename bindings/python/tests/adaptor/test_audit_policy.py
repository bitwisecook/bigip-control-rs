# SPDX-License-Identifier: MIT
"""The audit policy: ``on-recovery`` by default, ``always`` on request."""

from __future__ import annotations

import asyncio
import unittest

from bigip_control import Adaptor, AsyncAdaptor, Connection, RestDriver, pool
from bigip_control.preview import AuditedField, CommitAudit
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), ("/P/web2:8443", 1)])


def ratio_audit(audit: CommitAudit) -> AuditedField:
    [field] = [f for f in audit.fields if f.path.endswith("ratio")]
    return field


class AuditPolicyTest(unittest.TestCase):
    def test_a_commit_has_an_audit_only_when_the_transaction_asks(self) -> None:
        east = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}).device("east-a")
        tx = east.transaction()
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 5
        self.assertIsNone(tx.commit().audit)

        tx = east.transaction(audit="always")
        tx.edit(pool(POOL)).members["web1:8443"].ratio = 6
        audit = tx.commit().audit
        assert audit is not None
        self.assertEqual(audit.verdict, "committed")
        self.assertEqual(audit.key, pool(POOL))
        self.assertEqual(ratio_audit(audit).standing, "after")

        with self.assertRaises(ValueError):
            east.transaction(audit="never")

    def test_the_async_outcome_gives_the_audit(self) -> None:
        async def run() -> CommitAudit | None:
            async with AsyncAdaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}) as adaptor:
                tx = adaptor.device("east-a").transaction(audit="always")
                tx.edit(pool(POOL)).members["web1:8443"].ratio = 5
                return (await tx.commit()).audit

        audit = asyncio.run(run())
        assert audit is not None
        self.assertEqual(audit.verdict, "committed")


if __name__ == "__main__":
    unittest.main()
