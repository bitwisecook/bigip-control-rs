# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The vertical slice from Python: a pool member ratio edit through the one write path."""

import tempfile
import unittest
from collections.abc import Sequence

from bigip_control import (
    Adaptor,
    Device,
    Key,
    Transaction,
    BigipError,
    ConflictError,
    FieldState,
    InDoubtError,
    Observation,
    Place,
    ArchiveDriver,
    Connection,
    RestDriver,
    TmshDriver,
    TmuiDriver,
    Providers,
    StaleError,
    pool,
)
from bigip_control.errors import DeniedError
from bigip_control import transport
from bigip_control.transport import Request
from bigip_control.driver.rest import Response
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 1)])


class Inventory:
    """A source of the customer. It gives the pool from the fixture as canonical observations."""

    name = "inventory"

    def __init__(self, device: FixtureDevice, complete: bool = True) -> None:
        self.device = device
        self.complete = complete

    def observe(self, keys: Sequence[Key]) -> list[Observation]:
        out = []
        for key in keys:
            members = self.device.members(key.name or "")
            if not members:
                out.append(Observation(key, source=self.name, presence="absent"))
                continue
            revision = max([self.device.generation(key.name or "") or 0] + [m[3] for m in members])
            observation = Observation(key, source=self.name, revision=revision, complete=self.complete)
            if self.complete:
                # The inventory keeps every field of the catalogue, as the device has it.
                observation.set("description", FieldState.unset())
                observation.set("load-balancing-mode", FieldState.explicit("round-robin"))
                # The member list is a fact: the names of the members.
                observation.set("members", FieldState.explicit([m[0] for m in members]))
                observation.set("monitor", FieldState.unset())
                for name, ratio, session, _ in members:
                    part = Observation(
                        key.part("ltm/pool/members", name), source=self.name, revision=revision
                    )
                    node = name.rsplit(":", 1)[0]
                    part.set("address", FieldState.opaque(node.rsplit("/", 1)[-1]))
                    part.set("description", FieldState.unset())
                    part.set("monitor", FieldState.explicit("default"))
                    part.set("node", FieldState.explicit(node))
                    part.set("priority-group", FieldState.explicit(0))
                    part.set("ratio", FieldState.explicit(ratio))
                    part.set("session", FieldState.explicit(session))
                    observation.add_part(part)
            out.append(observation)
        return out


class Driver(transport.Exchange):
    """A driver of the program. It sends each request to the fixture."""

    def __init__(self, device: FixtureDevice) -> None:
        self.device = device
        self.sent = 0

    def send(self, request: Request) -> Response:
        self.sent += 1
        return self.device.send(request)


def edit(device: Device, request_id: str | None = None, ratio: int = 5, member: str = "web1:8443") -> Transaction:
    tx = device.transaction(request_id=request_id)
    tx.edit(pool(POOL)).members[member].ratio = ratio
    return tx


class AdaptorTest(unittest.TestCase):
    def test_a_load_names_a_kind_or_keys(self) -> None:
        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}).device("east-a")
        with self.assertRaises(ValueError):
            device.load()
        with self.assertRaises(ValueError):
            device.load(name="/P/checkout")
        with self.assertRaises(BigipError) as raised:
            device.load("ltm/pool", follow=["no-such-link"])
        self.assertEqual(raised.exception.code, "bigip.load.unknown")
        with self.assertRaises(BigipError):
            device.key("ltm/no-such-kind", "/Common/x")

    def test_a_customer_source_gives_the_same_view_and_preview_and_rest_writes(self) -> None:
        built_in = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
        expected_view = built_in.device("east-a").load(keys=[pool(POOL)])
        expected = edit(built_in.device("east-a"))
        expected.load()

        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.in_memory())
        adaptor.add_source("east-a", Inventory(device), place=Place.ANY)
        view = adaptor.device("east-a").load(keys=[pool(POOL)])
        self.assertTrue(view.same_facts(expected_view))
        observed = view.get(pool(POOL))
        assert observed is not None
        self.assertEqual(observed.source, "inventory")

        with edit(adaptor.device("east-a")) as tx:
            tx.load()
            preview = tx.preview()
            self.assertEqual(preview.as_dict(), expected.preview().as_dict())
            self.assertEqual(preview.units[0]["writes"], [f"{POOL}.members.{WEB1}", f"{POOL}.members.{WEB2}"])
            self.assertEqual(preview.changes[0]["path"], ["members", WEB1, "ratio"])
            outcome = tx.commit()
        self.assertTrue(outcome.committed)
        self.assertEqual((device.ratio(POOL, WEB1), device.ratio(POOL, WEB2)), (5, 1))
        self.assertEqual(device.commits, 1)
        self.assertTrue(any(m == "PATCH" and p.startswith("/mgmt/tm/transaction/") for m, p in device.log))

    def test_a_profile_with_an_account_refuses_what_its_role_does_not_permit(self) -> None:
        device = fixture()
        device.add_user("tenant-op", "tmsh", "P", "operator")
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(device).with_account("tenant-op"))}, providers=Providers.in_memory()
        )
        with self.assertRaises(DeniedError) as refused:
            edit(adaptor.device("east-a")).commit()
        self.assertEqual(refused.exception.code, "bigip.access.not-in-role")
        self.assertEqual(device.ratio(POOL, WEB1), 2)

    def test_a_driver_of_the_program_carries_the_write(self) -> None:
        device = fixture()
        driver = Driver(device)
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(driver))})
        outcome = edit(adaptor.device("east-a"), request_id="change-1").commit()
        self.assertTrue(outcome.committed)
        self.assertEqual(device.ratio(POOL, WEB1), 5)
        self.assertGreater(driver.sent, 3)
        self.assertEqual(adaptor.run(outcome.run.id).status().state, "committed")

        reverted = outcome.revert()
        self.assertTrue(reverted.committed)
        self.assertEqual(device.ratio(POOL, WEB1), 2)

    def test_a_list_of_drivers_reads_and_writes_through_its_first_driver(self) -> None:
        device = fixture()
        driver = Driver(device)
        drivers = [TmshDriver(Connection.fixture(device)), RestDriver(Connection.exchange(driver))]
        adaptor = Adaptor.open({"east-a": drivers})
        view = adaptor.device("east-a").load(keys=[pool(POOL)])
        observed = view.get(pool(POOL))
        assert observed is not None
        # tmsh answers first and gives each field that it reads.
        self.assertEqual(observed.source, "tmsh")
        name = next(iter(observed.fields))
        self.assertEqual(observed.source_of(name), "tmsh")
        self.assertEqual(observed.sources, {})
        for difference in view.differences():
            self.assertEqual(difference.source, "tmsh")
            self.assertTrue(difference.others)

        with edit(adaptor.device("east-a"), request_id="ordered-1") as tx:
            tx.load()
            # tmsh carries the whole change, so it is one switch, not groups.
            self.assertEqual(tx.preview().groups, [])
            tx.accept_ordered()
            outcome = tx.commit()
        self.assertTrue(outcome.committed)
        self.assertEqual(device.ratio(POOL, WEB1), 5)
        # REST only read the identity, which each driver gives, to compare.
        self.assertEqual([m for m, _ in device.log if m in ("POST", "PUT", "PATCH", "DELETE")], [])
        self.assertEqual(driver.sent, 1)
        outcome.accept_ordered()

    def test_a_list_of_drivers_takes_only_rest_and_tmsh(self) -> None:
        drivers = [RestDriver(Connection.fixture(fixture())), ArchiveDriver(Connection.bytes("a.scf", b""))]
        with self.assertRaises(BigipError) as refused:
            Adaptor.open({"east-a": drivers})
        self.assertEqual(refused.exception.code, "bigip.adaptor.drivers")
        with self.assertRaises(TypeError):
            Adaptor.open({"east-a": TmuiDriver(Connection.fixture(fixture()))})

    def test_an_incomplete_baseline_is_refused_before_anything_is_sent(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        adaptor.add_source("east-a", Inventory(device, complete=False))
        tx = edit(adaptor.device("east-a"))
        tx.load()
        self.assertEqual(tx.preview().blocker_codes, ["bigip.preview.incomplete-baseline"])
        with self.assertRaises(StaleError) as refused:
            tx.commit()
        self.assertEqual(refused.exception.class_, "stale")
        self.assertTrue(all(method == "GET" for method, _ in device.log))

    def test_an_overlapping_writer_gives_stale(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        tx = edit(adaptor.device("east-a"))
        tx.load()
        device.operator_edit(POOL, WEB2, ratio=3)
        with self.assertRaises(StaleError) as refused:
            tx.qualify()
        self.assertEqual(refused.exception.code, "bigip.preview.changed")
        self.assertFalse(refused.exception.retryable())
        self.assertIsInstance(refused.exception, BigipError)
        self.assertEqual(device.commits, 0)

    def test_a_reused_request_id_is_a_conflict(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        tx = edit(adaptor.device("east-a"), request_id="same")
        run = tx.submit()
        self.assertEqual(tx.submit().id, run.id)
        self.assertTrue(run.outcome().committed)
        with self.assertRaises(ConflictError) as reused:
            edit(adaptor.device("east-a"), request_id="same", ratio=9).submit()
        self.assertEqual(reused.exception.code, "bigip.request.reused")

    def test_a_lost_reply_of_the_commit_resumes_and_is_never_sent_again(self) -> None:
        device = fixture()
        with tempfile.TemporaryDirectory() as journal:
            adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.journal(journal))
            device.fault("PATCH", "/mgmt/tm/transaction/", True)
            with self.assertRaises(InDoubtError) as doubt:
                edit(adaptor.device("east-a"), request_id="lost").commit()
            self.assertFalse(doubt.exception.retryable())
            self.assertEqual(device.commits, 1)

            later = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.journal(journal))
            self.assertEqual(doubt.exception.last_attempt.delivery, "maybe-delivered")
            outcome = later.run(doubt.exception.run.id).outcome()
            self.assertTrue(outcome.committed)
            self.assertEqual(device.commits, 1)
            self.assertEqual(device.ratio(POOL, WEB1), 5)


    def test_a_prepared_transaction_switches_on_commit_or_stops(self) -> None:
        device = fixture()
        device.add_portal("/P/portal")
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.in_memory())
        east = adaptor.device("east-a")
        item = east.key("apm/policy/policy-item", "/P/portal_ent")

        tx = edit(east, ratio=7)
        tx.set(item, ["caption"], "Begin")
        tx.set_hold_limit(120)
        prepared = tx.prepare()
        self.assertEqual(len(prepared.preview.units), 3)
        self.assertEqual(prepared.run.status().state, "prepared")
        self.assertEqual((device.ratio(POOL, WEB1), device.locks), (2, 6))
        self.assertTrue(prepared.commit().committed)
        self.assertEqual((device.ratio(POOL, WEB1), device.locks), (7, 0))
        with self.assertRaises(ConflictError):
            prepared.stop()

        tx = edit(east, ratio=3)
        tx.set(item, ["caption"], "Again")
        self.assertEqual(tx.prepare().stop().state, "stopped")
        self.assertEqual((device.ratio(POOL, WEB1), device.locks), (7, 0))

if __name__ == "__main__":
    unittest.main()
