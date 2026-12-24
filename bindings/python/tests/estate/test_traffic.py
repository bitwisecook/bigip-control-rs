# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""One service through its estates, with a strategy and a traffic control in Python."""

import contextlib
import io
import json
import runpy
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any
from unittest import mock

from bigip_control import (
    Adaptor,
    BigipError,
    Connection,
    Estate,
    InDoubtError,
    InvalidError,
    Providers,
    RestDriver,
    Stage,
    pool,
)
from bigip_control.application import BlueGreen, Canary
from bigip_control.release import FULL, ReleaseView, traffic_stages
from bigip_control.transport import Request, Response
from bigip_control.transport.fixture import FixtureDevice

EXAMPLE = runpy.run_path(str(Path(__file__).parents[2] / "examples/orchestrator/traffic.py"))
POOL, BLUE, GREEN, Ratios = (EXAMPLE[name] for name in ("POOL", "BLUE", "GREEN", "Ratios"))
canary_and_back, new_device = EXAMPLE["canary_and_back"], EXAMPLE["device"]
CANARY = Canary([{"edge": 1_000}, {"edge": FULL}])
EXTERNAL = json.loads(
    '[{"name": "tenth", "green": {"edge": 1000}}, {"name": "half", "green": {"edge": 5000}},'
    ' {"name": "all", "green": {"edge": 10000}}]'
)


def service(**scopes: Any) -> ReleaseView:
    return {
        "application": "checkout", "blue_revision": "v1", "green_revision": "v2",
        "scopes": {"edge": {"granularity": 100}, **scopes},
    }


def green(device: FixtureDevice) -> int:
    member = next(member for member in device.members(POOL) if member[0] == GREEN)
    return member[1] if member[2] == "user-enabled" else 0


class Monitored:
    """The exchange of a pool with a monitor: the device gives an enabled member as ``monitor-enabled``."""

    def __init__(self, peer: FixtureDevice) -> None:
        self.peer = peer

    def send(self, request: Request) -> Response:
        reply = self.peer.send(request)
        return Response(reply.status, reply.headers, reply.content.replace(b'"user-enabled"', b'"monitor-enabled"'))


class TrafficTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.journal = Path(folder.name)
        self.peers = {"a": new_device(), "b": new_device()}

    def estate(self) -> Estate:
        """Opens the journal again, as a new process does."""
        drivers = {name: RestDriver(Connection.exchange(peer)) for name, peer in self.peers.items()}
        return Estate(Adaptor.open(drivers, Providers.journal(self.journal)))

    def draft(self, stage: Any, control: Any = None, estate: Estate | None = None) -> Any:
        tx = (estate or self.estate()).transaction("checkout-v2", Stage(stage["name"], list(self.peers)))
        tx.use_traffic_stage(stage, {"edge": set(self.peers)}, control or Ratios())
        return tx

    def refused(self, code: str, call: Any, *arguments: Any) -> str:
        with self.assertRaises(BigipError) as raised:
            call(*arguments)
        self.assertEqual(raised.exception.code, code)
        return str(raised.exception)

    def test_each_strategy_and_dispatch_moves_the_same_service(self) -> None:
        cases = [(BlueGreen(), [100]), (CANARY, [10, 100]), (canary_and_back, [10, 0, 100]), (EXTERNAL, [10, 50, 100])]
        for limit in (1, 10):
            for strategy, expected in cases:
                with self.subTest(limit=limit, expected=expected), tempfile.TemporaryDirectory() as folder:
                    self.journal, self.peers = Path(folder), {"a": new_device(), "b": new_device()}
                    seen = []
                    for stage in traffic_stages(service(), strategy):
                        self.draft(stage, estate=self.estate().parallel(limit)).commit(timeout=20)
                        shares = {green(peer) for peer in self.peers.values()}
                        self.assertEqual(len(shares), 1)
                        seen += shares
                    self.assertEqual(seen, expected)

    def test_a_pool_with_a_monitor_moves_the_same_service(self) -> None:
        drivers = {name: RestDriver(Connection.exchange(Monitored(peer))) for name, peer in self.peers.items()}
        adaptor = Adaptor.open(drivers, Providers.journal(self.journal))
        estate = Estate(adaptor)
        found = adaptor.device("a").load(keys=[pool(POOL)]).observation(pool(POOL))
        self.assertEqual(found.parts[BLUE].field("session").value, "monitor-enabled")
        # The second stage starts only if the control reads the 10 percent of the first one.
        seen = []
        for stage in traffic_stages(service(), CANARY):
            self.draft(stage, estate=estate).commit(timeout=20)
            seen.append([green(peer) for peer in self.peers.values()])
        self.assertEqual(seen, [[10, 10], [100, 100]])

    def test_the_estate_and_a_direct_call_plan_the_same_change(self) -> None:
        del self.peers["b"]
        estate = self.estate()
        adaptor = Adaptor.open({"a": RestDriver(Connection.exchange(self.peers["a"]))})
        direct = adaptor.device("a").transaction()
        Ratios().edit("edge", "a", 1_000, direct)
        direct.load()
        planned = self.draft(traffic_stages(service(), CANARY)[0], estate=estate).preview()["a"].as_dict()
        self.assertEqual(planned["units"], direct.preview().as_dict()["units"])
        self.assertEqual(self.peers["a"].commits, 0)

    def test_a_delegated_folder_limits_the_control(self) -> None:
        shared = FixtureDevice.with_pool("/Shared/release", [(BLUE, 100), (GREEN, 1)])
        shared.operator_edit("/Shared/release", GREEN, session="user-disabled")
        for device, denied in ((shared, True), (new_device(), False)):
            device.add_user("bundle", "none", "P", "manager")
            path = "/Shared/release" if denied else POOL
            driver = RestDriver(Connection.exchange(device).with_account("bundle"))
            estate = Estate(Adaptor.open({"a": driver}, Providers.journal(self.journal / path[1:2])))
            tx = estate.transaction("checkout-v2", Stage("stage-1", ["a"]))
            with mock.patch.dict(Ratios.edit.__globals__, POOL=path):
                tx.use_traffic_stage(traffic_stages(service(), CANARY)[0], {"edge": ["a"]}, Ratios())
                if denied:
                    with self.assertRaises(PermissionError):
                        tx.commit()
                else:
                    tx.commit()
            self.assertEqual(device.ratio(path, GREEN), 1 if denied else 10)

    def test_a_dns_that_cannot_tell_the_revisions_apart_is_not_a_control(self) -> None:
        view = service(dns={"excluded": "the two revisions have one address"})
        with self.assertRaisesRegex(InvalidError, "dns: the two revisions have one address"):
            traffic_stages(view, BlueGreen())
        stages = traffic_stages(view, canary_and_back)
        self.assertEqual([list(stage["shares"]) for stage in stages], [["edge"]] * 3)
        self.assertTrue(stages[2]["promotion"])

    def test_a_strategy_cannot_give_a_stage_that_is_not_possible(self) -> None:
        for share, scope, fault in ((1_050, "edge", "smallest change"), (0, "edge", "change"), (1, "west", "unknown")):
            with self.assertRaisesRegex(InvalidError, fault):
                traffic_stages(service(), [{"name": "one", "green": {scope: share}}])
        with self.assertRaises(ZeroDivisionError):
            traffic_stages(service(), lambda view: [1 // 0])  # type: ignore[list-item]

    def test_a_new_process_resolves_the_stage_and_continues_from_its_record(self) -> None:
        stages = traffic_stages(service(), CANARY)
        first = self.draft(stages[0])
        prepared = first.prepare(timeout=10)
        # The reply of the first switch is lost, and the process stops.
        self.peers["a"].fault("PATCH", "/mgmt/tm/transaction/", True)
        with self.assertRaises(InDoubtError):
            prepared.commit(timeout=10)
        self.assertEqual(green(self.peers["b"]), 0)
        sent = self.peers["a"].commits

        second = self.estate()
        self.assertEqual([status.state for status in second.recover(timeout=10)], ["committed"])
        self.assertEqual((self.peers["a"].commits, green(self.peers["b"])), (sent, 10))
        record = second.status(first.id).release_stage
        self.assertEqual(
            record, {"number": 1, "control": "acme/ratios-1", "shares": {"edge": {"before": 0, "after": 1_000}}}
        )
        assert record is not None
        view = service(edge={"green": record["shares"]["edge"]["after"], "granularity": 100})
        rest = traffic_stages(view, [{"name": "stage-2", "green": {"edge": FULL}}])[0]
        self.assertEqual(rest["shares"], stages[1]["shares"])
        self.draft(rest, estate=second).commit(timeout=10)
        self.assertEqual([green(peer) for peer in self.peers.values()], [100, 100])

    def test_a_stage_refuses_a_share_that_it_did_not_plan_for(self) -> None:
        stages = traffic_stages(service(), CANARY)
        self.refused("bigip.release.changed", self.draft(stages[1]).preview)
        tx = self.draft(stages[0])
        tx.preview()
        self.peers["b"].operator_edit(POOL, GREEN, ratio=70, session="user-enabled")
        self.refused("bigip.release.changed", tx.commit)
        self.assertEqual([peer.commits for peer in self.peers.values()], [0, 0])

    def test_a_stage_needs_each_peer_and_only_the_declared_objects(self) -> None:
        stage = traffic_stages(service(), CANARY)[0]
        with mock.patch.object(Ratios, "resources", lambda *_: [pool("/P/other")]):
            self.assertIn("did not declare", self.refused("bigip.estate.violations", self.draft, stage))
        tx = self.estate().transaction("checkout-v2", Stage("stage-1", ["a"]))
        for scopes, fault in (({"edge": ["a", "b"]}, "exactly the devices a, b"), ({}, "no device moves")):
            self.assertIn(
                fault, self.refused("bigip.estate.violations", tx.use_traffic_stage, stage, scopes, Ratios())
            )

    def test_a_fault_of_a_control_stops_the_stage(self) -> None:
        stage = traffic_stages(service(), CANARY)[0]
        with mock.patch.object(Ratios, "edit", side_effect=LookupError("no table")), self.assertRaises(LookupError):
            self.draft(stage)
        tx = self.draft(stage)
        with (
            mock.patch.object(Ratios, "share", side_effect=LookupError("no table")),
            mock.patch.object(sys, "unraisablehook") as hook,
        ):
            self.assertIn("no known share", self.refused("bigip.release.changed", tx.commit))
        self.assertIsInstance(hook.call_args.args[0].exc_value, LookupError)
        self.assertEqual([peer.commits for peer in self.peers.values()], [0, 0])

    def test_the_example_ends_with_all_the_traffic_on_green(self) -> None:
        with contextlib.redirect_stdout(io.StringIO()) as out:
            EXAMPLE["main"]()
        last = out.getvalue().splitlines()[-1]
        self.assertEqual(last, f"all lb-b {BLUE} 100 user-disabled {GREEN} 100 user-enabled")


if __name__ == "__main__":
    unittest.main()
