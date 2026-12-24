# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""An extension of a customer in Python: a kind, a placement rule, an allocator and names."""

import contextlib
import io
import runpy
import tempfile
import threading
import time
import unittest
from pathlib import Path
from typing import Any
from unittest import mock

from bigip_control import (
    Adaptor,
    BigipError,
    Connection,
    Estate,
    EstateDefinition,
    InDoubtError,
    InvalidError,
    Providers,
    RefusedError,
    RestDriver,
    Stage,
    UnsupportedError,
    names_for_placement,
)
from bigip_control.extension import ExtensionError, adopted
from bigip_control.transport.fixture import FixtureDevice

EXAMPLE = runpy.run_path(str(Path(__file__).parents[2] / "examples/estate/extension.py"))
WORKLOAD, ESTATE, AUTHORITIES = EXAMPLE["WORKLOAD"], EXAMPLE["ESTATE"], EXAMPLE["AUTHORITIES"]
FUNCTIONS = [EXAMPLE["has_pool"], EXAMPLE["one_pool"]]
AcmeNames = EXAMPLE["AcmeNames"]
WEB = {"objects": [{"authority": "edge-2", "kind": "ltm/virtual", "name": "/P/web"}]}
OLD = "198.51.100.1:443"
# One request has the same proposal each time.
UNTIL = int(time.time()) + 3600


class Ipam(EXAMPLE["Ipam"]):  # type: ignore[misc]
    """The allocator of the example, with one fault at a time."""

    def __init__(self, *addresses: str) -> None:
        super().__init__(*addresses)
        self.requests: list[str] = []
        self.before: Exception | None = None
        self.after: Exception | None = None

    def reserve(self, proposal: Any, revision: str, operation: str) -> Any:
        self.requests.append(operation)
        before, self.before = self.before, None
        if before:
            raise before
        answer = super().reserve(proposal, revision, operation)
        after, self.after = self.after, None
        if after:
            raise after
        return answer


def proposal(id: str = "checkout/web/v4", address: str | None = None) -> Any:
    return {
        "id": id, "scope": "internet", "pool": "public-web", "purpose": "public-web", "family": "v4",
        "address": address, "units": 1, "until": UNTIL,
    }


def unknown(operation: str) -> dict[str, Any]:
    return {"operation": operation, "status": "unknown", "epoch": 0, "scope": "", "pool": "", "units": 0}


def placed() -> dict[str, Any]:
    return EstateDefinition.loads(ESTATE, functions=FUNCTIONS).snapshot().place("checkout", "edge")


class AllocatorTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.journal = Path(folder.name)
        self.device = FixtureDevice.with_pool("/P/old", [("/P/web1:8443", 1)])
        self.device.add_listener("/P/web", OLD)
        self.ipam = Ipam("192.0.2.10", "192.0.2.11")
        self.open()

    def open(self) -> None:
        """Opens the journal again, as a new process does."""
        self.adaptor = Adaptor.open(
            {"edge-2": RestDriver(Connection.exchange(self.device))},
            Providers.journal(self.journal).allocator(self.ipam),
        )
        self.allocations = self.adaptor.allocations("ipam")

    def stage(self, held: Any) -> Any:
        tx = Estate(self.adaptor).transaction("release-1", Stage("edge", ["edge-2"]))
        address = held["allocation"]["address"]
        names = names_for_placement(
            WORKLOAD, placed(), AUTHORITIES, AcmeNames(),
            facts={"backend": {"address": address}},
            bound=[adopted("web", "edge-2", "ltm/virtual", "/P/web")],
        )
        edge = self.adaptor.device("edge-2")
        edge.adopt([edge.key("ltm/virtual", "/P/web")], owner="payments", managed=[], actor="a", approval="b")
        values = {"web.destination": f"{address}:443"}
        tx.use_placement(WORKLOAD, placed(), AUTHORITIES, names=names, values=values)
        tx.use_allocation(held["id"], WEB)
        return tx

    def test_an_address_serves_and_goes_back_after_a_drain(self) -> None:
        held = self.allocations.reserve("release-1", proposal(), "0", timeout=10)
        tx = self.stage(held)
        self.assertTrue(tx.preview()["edge-2"].is_ready())
        self.assertEqual((self.device.commits, self.device.destination("/P/web")), (0, OLD))
        self.assertEqual(self.ipam.held[held["id"]]["status"], "tentative")

        tx.commit(timeout=10)
        self.assertEqual(self.device.destination("/P/web"), "192.0.2.10:443")
        self.assertEqual(self.ipam.held[held["id"]]["status"], "committed")

        for enabled, connections in ((True, [0]), (False, [0, 2]), (False, [])):
            self.device.set_listener("/P/web", enabled, connections)
            with self.assertRaises(BigipError) as raised:
                self.allocations.drain(held["id"])
            self.assertEqual(raised.exception.code, "bigip.allocation.in-use")
        self.device.set_listener("/P/web", False, [0, 0])
        self.allocations.drain(held["id"])
        with self.assertRaises(BigipError) as raised:
            self.allocations.release(held["id"])
        self.assertEqual(raised.exception.code, "bigip.allocation.in-use")

        edge = self.adaptor.device("edge-2")
        change = edge.transaction("away", owner="payments")
        change.set(edge.key("ltm/virtual", "/P/web"), ["destination"], OLD)
        change.load()
        self.assertTrue(change.commit().committed)
        self.open()
        self.assertEqual(self.allocations.release(held["id"])["state"], "released")
        self.assertEqual(self.ipam.held[held["id"]]["status"], "released")

    def test_the_loser_of_a_race_gets_no_other_address(self) -> None:
        held = self.allocations.reserve("one", proposal("one", "192.0.2.10"), "0")
        self.assertEqual(held["allocation"]["address"], "192.0.2.10")
        with self.assertRaises(RefusedError) as raised:
            self.allocations.reserve("two", proposal("two", "192.0.2.10"), "0")
        self.assertEqual(raised.exception.code, "bigip.allocation.refused")
        self.assertEqual(len(self.ipam.held), 1)

    def test_a_lost_reply_is_resolved_by_the_same_operation_in_a_new_process(self) -> None:
        for fault in (TimeoutError("late"), ExtensionError("acme.ipam.closed", "closed", class_="unavailable")):
            name = type(fault).__name__
            with self.subTest(name):
                request, calls = proposal(name), len(self.ipam.requests)
                self.ipam.after = fault
                with mock.patch.object(self.ipam, "inspect", unknown), self.assertRaises(InDoubtError):
                    self.allocations.reserve(name, request, "0")
                self.open()
                held = self.allocations.reserve(name, request, "0")
                self.assertEqual(held["state"], "held")
                self.assertEqual(self.ipam.requests[calls:], [held["id"]])

    def test_a_commit_in_doubt_exposes_nothing_and_the_address_can_go_back(self) -> None:
        held = self.allocations.reserve("release-1", proposal(), "0")
        prepared = self.stage(held).prepare(timeout=10)
        commit = self.ipam.commit

        def lost(*arguments: Any) -> None:
            commit(*arguments)
            raise ConnectionError("no reply")

        with mock.patch.multiple(self.ipam, commit=lost, inspect=unknown), self.assertRaises(InDoubtError):
            prepared.commit(timeout=10)
        self.assertEqual(self.device.destination("/P/web"), OLD)
        self.assertEqual(self.allocations.recover()[0]["allocation"]["status"], "committed")
        self.assertEqual(self.allocations.release(held["id"])["state"], "released")

    def test_a_request_that_was_not_sent_can_start_again(self) -> None:
        self.ipam.before = ExtensionError("acme.ipam.closed", "closed", class_="unavailable", delivery="not-sent")
        with self.assertRaises(BigipError) as raised:
            self.allocations.reserve("one", proposal(), "0")
        self.assertEqual((raised.exception.code, raised.exception.class_), ("acme.ipam.closed", "unavailable"))
        self.assertEqual(self.allocations.reserve("one", proposal(), "0")["state"], "held")
        self.assertEqual(len(self.ipam.requests), 2)

    def test_an_answer_with_the_wrong_form_is_not_a_refusal(self) -> None:
        self.ipam.reserve = lambda *_: {"status": "tentative"}
        with self.assertRaises(BigipError):
            self.allocations.reserve("one", proposal(), "0")
        self.assertEqual([record["state"] for record in self.allocations.recover()], ["requested"])

    def test_a_lost_reservation_stops_the_stage_before_a_device_changes(self) -> None:
        held = self.allocations.reserve("release-1", proposal(), "0")
        tx = self.stage(held)
        self.ipam.held[held["id"]] = {**self.ipam.held[held["id"]], "status": "expired", "epoch": 2}
        before = self.device.commits
        with self.assertRaises(BigipError) as raised:
            tx.commit(timeout=10)
        self.assertEqual(raised.exception.code, "bigip.allocation.lost")
        self.assertEqual((self.device.commits, self.device.destination("/P/web")), (before, OLD))

    def test_a_wait_can_end_before_the_allocator_answers(self) -> None:
        entered, release = threading.Event(), threading.Event()
        reserve = self.ipam.reserve

        def slow(*arguments: Any) -> Any:
            entered.set()
            release.wait(10)
            return reserve(*arguments)

        self.ipam.reserve = slow
        with self.assertRaises(TimeoutError):
            self.allocations.reserve("one", proposal(), "0", timeout=0.3)
        self.assertTrue(entered.is_set())
        release.set()
        self.ipam.reserve = reserve
        held = self.allocations.reserve("one", proposal(), "0", timeout=10)
        self.assertEqual((held["state"], list(self.ipam.held)), ("held", [held["id"]]))

    def test_another_version_needs_the_consent_of_the_allocator(self) -> None:
        held = self.allocations.reserve("one", proposal(), "0")
        self.ipam.version = "2"
        self.open()
        with self.assertRaises(UnsupportedError) as raised:
            self.allocations.check(held["id"])
        self.assertEqual(raised.exception.code, "bigip.allocation.provider")
        self.ipam.accepts = lambda version: version == "1"
        self.assertEqual(self.allocations.check(held["id"])["state"], "held")

    def test_an_async_allocator_is_refused(self) -> None:
        async def reserve(*_: object) -> None: ...

        self.ipam.reserve = reserve
        with self.assertRaises(UnsupportedError) as raised:
            Providers.in_memory().allocator(self.ipam)
        self.assertEqual(raised.exception.code, "bigip.call.async-in-sync")
        with self.assertRaises(UnsupportedError):
            self.adaptor.allocations("other")


class NamesTest(unittest.TestCase):
    def names(self, address: str = "192.0.2.10", document: str = WORKLOAD, version: str = "acme-3", **more: Any) -> Any:
        policy = more.pop("policy", None) or AcmeNames()
        policy.version = version
        facts = {component: {"address": address} for component in ("web", "backend")}
        return names_for_placement(document, placed(), AUTHORITIES, policy, **{"facts": facts, **more})

    def refusal(self, *arguments: Any, **more: Any) -> str:
        with self.assertRaises(BigipError) as raised:
            self.names(*arguments, **more)
        return raised.exception.code

    def test_a_bound_name_stays_when_the_policy_or_its_facts_change(self) -> None:
        first = self.names()
        self.assertEqual([name["path"] for name in first], ["/P/PL_CHECKOUT_192_0_2_10", "/P/VS_CHECKOUT_192_0_2_10"])
        self.assertEqual(first[0]["source"]["policy"]["version"], "acme-3")
        self.assertEqual(self.names("192.0.2.11", version="acme-4", bound=first), first)

    def test_a_rename_and_an_unsafe_name_are_refused(self) -> None:
        bound = [adopted("web", "edge-2", "ltm/virtual", "/P/web")]
        explicit = WORKLOAD.replace("kind: ltm/virtual", "kind: ltm/virtual\n    name: /P/new")
        self.assertEqual(self.refusal(document=explicit, bound=bound), "bigip.naming.conflict")
        self.assertEqual(self.refusal("10 20"), "bigip.naming.invalid")
        monitor = WORKLOAD.replace("ltm/pool", "ltm/monitor/tcp")
        self.assertEqual(self.refusal(document=monitor), "bigip.naming.missing")

    def test_the_exception_of_a_policy_arrives_as_it_is(self) -> None:
        with self.assertRaises(KeyError):
            self.names(facts={})


class DefinitionTest(unittest.TestCase):
    def test_the_example_goes_from_the_kind_to_a_named_device_change(self) -> None:
        for commit, serves in ((False, OLD), (True, "192.0.2.10:443")):
            with contextlib.redirect_stdout(io.StringIO()) as out:
                EXAMPLE["main"](commit)
            self.assertIn("ltm/pool /P/PL_CHECKOUT_192_0_2_10", out.getvalue())
            self.assertTrue(out.getvalue().endswith(f"ready True\nserves {serves}\n"))

    def test_a_kind_and_its_answers_do_without_the_functions(self) -> None:
        estate = EstateDefinition.loads(ESTATE, functions=FUNCTIONS)
        snapshot = estate.snapshot()
        self.assertEqual(snapshot.customs("acme/vip-pool")[0]["name"], "web")
        placement = snapshot.place("checkout", "edge", labels={"site": "west"})
        saved = EstateDefinition.loads(estate.dumps(), functions=FUNCTIONS).snapshot(answers=snapshot.answers())
        self.assertEqual(saved.place("checkout", "edge", labels={"site": "west"}), placement)

    def test_a_rule_and_a_fault_of_a_function_stop_the_placement(self) -> None:
        second = "custom acme/vip-pool api -version 1 -labels {purpose api} -on edge-2\n"
        snapshot = EstateDefinition.loads(ESTATE + second, functions=FUNCTIONS).snapshot()
        with self.assertRaisesRegex(InvalidError, "edge-2 needs one address pool"):
            snapshot.place("checkout", "edge")

        def has_pool(part: Any) -> list[str]:
            raise LookupError("no answer from the CMDB")

        with self.assertRaisesRegex(LookupError, "CMDB") as raised:
            EstateDefinition.loads(ESTATE, functions=[has_pool, FUNCTIONS[1]]).snapshot().place("checkout", "edge")
        self.assertIn("function has_pool", raised.exception.__notes__[0])

    def test_a_wrong_field_is_an_error(self) -> None:
        with self.assertRaisesRegex(InvalidError, "has_pool"):
            EstateDefinition.loads(ESTATE).snapshot()
        with self.assertRaisesRegex(ValueError, "lables"):
            EstateDefinition.loads(ESTATE, functions=FUNCTIONS).snapshot().place("checkout", "edge", lables={})


if __name__ == "__main__":
    unittest.main()
