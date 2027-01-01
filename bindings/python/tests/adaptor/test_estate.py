# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The estate transaction: one surface for the devices of a stage."""

import json
import unittest
from datetime import UTC, datetime, timedelta

from bigip_control import (
    Adaptor,
    Cohort,
    ConflictError,
    Estate,
    InDoubtError,
    InvalidError,
    PartialError,
    Preview,
    Connection,
    RestDriver,
    ServingPath,
    Stage,
    Transaction,
    pool,
)
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 1)])


def open_estate(**rules: object) -> tuple[Estate, FixtureDevice, FixtureDevice]:
    east, west = fixture(), fixture()
    adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(east)), "west-a": RestDriver(Connection.exchange(west))})
    return Estate(adaptor, rules or None), east, west  # type: ignore[arg-type]


def ratio_to(value: int):
    def edit(authority: str, tx: Transaction) -> None:
        tx.edit(pool(POOL)).members["web1:8443"].ratio = value

    return edit


class EstateTest(unittest.TestCase):
    def test_a_stage_commits_each_device_and_each_reverts(self) -> None:
        estate, east, west = open_estate()
        tx = estate.transaction("r-1", Stage("canary", ["east-a", "west-a"]))
        seen: list[str] = []

        def edit(authority: str, device_tx: Transaction) -> None:
            seen.append(authority)
            self.assertEqual(device_tx.request_id, f"r-1/canary/{authority}")
            ratio_to(5)(authority, device_tx)

        tx.edit_each(edit)
        self.assertEqual(seen, ["east-a", "west-a"])
        previews = tx.preview()
        self.assertEqual(sorted(previews), ["east-a", "west-a"])
        self.assertTrue(all(p.is_ready() for p in previews.values()))
        outcomes = tx.commit(timeout=10)
        self.assertTrue(all(o.committed for o in outcomes.values()))
        self.assertEqual((east.ratio(POOL, WEB1), west.ratio(POOL, WEB1)), (5, 5))
        for outcome in outcomes.values():
            self.assertTrue(outcome.revert().committed)
        self.assertEqual((east.ratio(POOL, WEB1), west.ratio(POOL, WEB1)), (2, 2))

    def test_native_workload_places_each_role_before_the_stage_commits(self) -> None:
        estate, east, west = open_estate()
        tx = estate.transaction("checkout", Stage("fleet", ["west-a", "east-a"]))
        document = """
version: 1
application: checkout
owner: payments
components:
  primary:
    kind: ltm/pool
    role: east
    name: /P/east-pool
    spec: {load-balancing-mode: ratio-member}
  secondary:
    kind: ltm/pool
    role: west
    name: /P/west-pool
    spec: {load-balancing-mode: least-connections-member}
"""
        with self.assertRaises(InvalidError):
            tx.use_workload(document, placement={"east": "east-a"})
        tx.use_workload(document, placement={"east": "east-a", "west": "west-a"})
        self.assertEqual(east.log, [])
        self.assertEqual(west.log, [])
        canary = estate.transaction("checkout", Stage("canary", ["east-a"]))
        canary.use_workload(document, placement={"east": "east-a", "west": "west-a"})
        self.assertEqual(list(canary.preview()), ["east-a"])
        self.assertEqual(west.log, [])
        previews = tx.preview()
        for authority, name in (("east-a", "/P/east-pool"), ("west-a", "/P/west-pool")):
            preview = previews[authority].as_dict()
            self.assertEqual([unit["footprint"] for unit in preview["units"]], [[name]])
        result = tx.commit(timeout=10)
        self.assertEqual(set(result), {"east-a", "west-a"})
        self.assertTrue(all(outcome.committed for outcome in result.values()))

    def test_a_rule_of_the_estate_stops_the_preview(self) -> None:
        def no_ratio_over_four(authority: str, preview: Preview) -> str | None:
            text = json.dumps(preview.as_dict())
            return f"{authority} sets a ratio over 4" if '"value": 9' in text or ": 9," in text else None

        estate, east, _ = open_estate(ratio=no_ratio_over_four)
        tx = estate.transaction("r-2", Stage("all", ["east-a", "west-a"]))
        tx.edit_each(ratio_to(9))
        with self.assertRaises(InvalidError) as raised:
            tx.commit()
        self.assertEqual(raised.exception.code, "bigip.estate.violations")
        self.assertIn("east-a sets a ratio over 4", raised.exception.message)
        self.assertEqual(east.commits, 0)

    def test_a_switch_in_doubt_after_the_decision_is_completed_by_recovery(self) -> None:
        estate, east, west = open_estate()
        tx = estate.transaction("r-3", Stage("all", ["east-a", "west-a"]))
        tx.edit_each(ratio_to(6))
        prepared = tx.prepare(timeout=10)
        estate_id = prepared.id
        # The reply of the switch of west is lost after the device ran it.
        west.fault("PATCH", "/mgmt/tm/transaction/", True)
        with self.assertRaises(InDoubtError):
            prepared.commit(timeout=10)
        status = estate.status(estate_id)
        self.assertEqual((status.state, status.decided), ("decided", True))
        self.assertEqual(status.participants, [("east-a", "switched"), ("west-a", "in-doubt")])
        recovered = estate.recover(timeout=10)
        self.assertEqual([s.state for s in recovered], ["committed"])
        self.assertEqual(recovered[0].epoch, 2)
        self.assertEqual((east.ratio(POOL, WEB1), west.ratio(POOL, WEB1)), (6, 6))

    def test_a_person_ends_a_stage_that_stays_decided(self) -> None:
        east, west = fixture(), fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(east)), "west-a": RestDriver(Connection.exchange(west))})
        estate = Estate(adaptor)
        tx = estate.transaction("r-4", Stage("all", ["east-a", "west-a"]))
        tx.edit_each(ratio_to(6))
        prepared = tx.prepare(timeout=10)
        estate_id = prepared.id
        east.fault("PATCH", "/mgmt/tm/transaction/", True)
        with self.assertRaises(InDoubtError):
            prepared.commit(timeout=10)
        # The switch of east has no known result yet.
        with self.assertRaises(ConflictError) as raised:
            estate.close(estate_id, actor="dana", reason="keep 6 on east", timeout=10)
        self.assertEqual(raised.exception.code, "bigip.lock.held")
        self.assertIsNone(estate.status(estate_id).closed)

        # This settles the run of east, and leaves the stage as it is.
        adaptor.recover(timeout=10)
        with self.assertRaises(InvalidError):
            estate.close(estate_id, actor=" ", reason="keep 6 on east")
        status = estate.close(estate_id, actor="dana", reason="keep 6 on east", timeout=10)
        self.assertEqual(status.state, "partial")
        assert status.closed is not None
        self.assertEqual((status.closed.actor, status.closed.reason), ("dana", "keep 6 on east"))
        self.assertLess(abs(datetime.now(UTC) - status.closed.at), timedelta(minutes=5))
        self.assertEqual(estate.status(estate_id).closed, status.closed)
        self.assertEqual((east.ratio(POOL, WEB1), west.ratio(POOL, WEB1)), (6, 2))
        self.assertEqual((east.locks, west.locks), (0, 0))
        self.assertEqual(estate.recover(timeout=10), [])

    def test_a_refusal_after_the_decision_reverts_by_default_and_holds_on_request(self) -> None:
        for policy, expected in (("revert", 2), ("hold", 7)):
            estate, east, west = open_estate()
            tx = estate.transaction(f"r-5-{policy}", Stage("all", ["east-a", "west-a"]))
            self.assertEqual(tx.policy, "revert")
            tx.policy = policy
            tx.edit_each(ratio_to(7))
            prepared = tx.prepare(timeout=10)
            # The device refuses each try of the switch of west.
            for _ in range(8):
                west.fault("PATCH", "/mgmt/tm/transaction/", False)
            with self.assertRaises(PartialError) as raised:
                prepared.commit(timeout=10)
            self.assertEqual(raised.exception.code, "bigip.estate.partial")
            self.assertEqual((east.ratio(POOL, WEB1), west.ratio(POOL, WEB1)), (expected, 2))
        with self.assertRaises(ValueError):
            tx.policy = "maybe"

    def test_a_stop_before_the_decision_aborts_every_participant(self) -> None:
        estate, east, west = open_estate()
        tx = estate.transaction("r-6", Stage("all", ["east-a", "west-a"]))
        tx.edit_each(ratio_to(8))
        status = tx.prepare(timeout=10).stop()
        self.assertEqual(status.state, "aborted")
        self.assertFalse(status.decided)
        self.assertEqual((east.ratio(POOL, WEB1), west.ratio(POOL, WEB1)), (2, 2))

    def test_the_wide_ip_switch_moves_the_traffic_after_every_device(self) -> None:
        east, west, dns = fixture(), fixture(), fixture()
        dns.add_wide_ip("/P/shop.example", [("/P/blue", True), ("/P/green", False)])
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(east)), "west-a": RestDriver(Connection.exchange(west)), "dns": RestDriver(Connection.exchange(dns))}
        )
        path = ServingPath(
            "shop",
            "dns",
            "/P/shop.example",
            (
                Cohort("/P/blue", [("east-a", "/P/vs_blue"), ("west-a", "/P/vs_blue")]),
                Cohort("/P/green", [("east-a", "/P/vs_green"), ("west-a", "/P/vs_green")]),
            ),
        )
        estate = Estate(adaptor, serving=[path])
        tx = estate.transaction("r-7", Stage("all", ["east-a", "west-a"]))
        self.assertEqual(tx.guarantee, "atomic-for-traffic")
        [plan] = tx.cohorts(timeout=10)
        self.assertEqual((plan.live.pool, plan.idle.pool), ("/P/blue", "/P/green"))
        tx.edit_each(ratio_to(3))
        outcomes = tx.commit(timeout=10)
        self.assertEqual(list(outcomes), ["east-a", "west-a", "traffic:shop"])
        self.assertEqual((east.ratio(POOL, WEB1), west.ratio(POOL, WEB1)), (3, 3))
        self.assertFalse(dns.gtm_pool_enabled("/P/blue"))
        self.assertTrue(dns.gtm_pool_enabled("/P/green"))
        no_path = Estate(adaptor).transaction("r-8", Stage("all", ["east-a"]))
        self.assertEqual(no_path.guarantee, "mixed-versions")

    def test_an_error_in_the_edit_function_is_raised(self) -> None:
        estate, _, _ = open_estate()
        tx = estate.transaction("r-4", Stage("all", ["east-a", "west-a"]))

        def broken(authority: str, device_tx: Transaction) -> None:
            raise RuntimeError(f"no edit for {authority}")

        with self.assertRaisesRegex(RuntimeError, "no edit for east-a"):
            tx.edit_each(broken)


if __name__ == "__main__":
    unittest.main()
