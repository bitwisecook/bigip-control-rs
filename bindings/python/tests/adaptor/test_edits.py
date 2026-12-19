# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The edits of a transaction from Python: clear, pending, converge, secret and stored previews."""

import unittest

from bigip_control import Adaptor, BigipError, Pending, Connection, RestDriver, Providers, StaleError, pool
from bigip_control.secret import SecretLookup, SecretToken, SecretValue
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"
PROBE = "/P/probe"


def fixture() -> FixtureDevice:
    return FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 1)])


def ratio_path(member: str = WEB1) -> list[str]:
    return ["members", member, "ratio"]


class Store:
    """A resolver of the program, with dummy values. It records each lookup."""

    def __init__(self) -> None:
        self.asked: list[str] = []

    def resolve(self, lookup: SecretLookup) -> object:
        self.asked.append(lookup.location)
        return {"probe-v1": "dummy-one", "probe-v2": SecretValue("dummy-two")}.get(lookup.location)


class EditsTest(unittest.TestCase):
    def test_an_owner_that_traffic_uses_changes_in_place_on_request(self) -> None:
        lab = fixture()
        lab.add_portal("/P/portal")
        lab.serve("/P/vs", "/P/portal")
        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(lab))}).device("east-a")
        item = device.key("apm/policy/policy-item", "/P/portal_ent")
        profile = device.key("apm/profile/access", "/P/portal")
        tx = device.transaction()
        tx.set(item, ["caption"], "Begin")
        with self.assertRaises(ValueError):
            tx.activation(profile, "maybe")  # type: ignore[arg-type]
        tx.activation(profile, "in-place")
        tx.load(timeout=10)
        preview = tx.preview()
        self.assertTrue(preview.is_ready())
        self.assertEqual(len(preview.in_place), 1)
        self.assertIn("before the switch", preview.in_place[0]["reason"])
        self.assertTrue(tx.commit(timeout=10).committed)
        # In place: no copy, and the item holds the change.
        self.assertEqual(lab.virtual_profiles("/P/vs"), ["/Common/http", "/P/portal"])
        self.assertEqual(lab.caption("/P/portal_ent"), "Begin")

    def test_an_activation_for_a_kind_without_a_choice_is_a_blocker(self) -> None:
        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}).device("east-a")
        tx = device.transaction()
        tx.activation(device.key("ltm/pool", POOL), "copy")
        tx.load(timeout=10)
        self.assertEqual(tx.preview().blocker_codes, ["bigip.activation.kind"])

    def test_a_clear_gives_the_field_its_default_and_reverts(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        tx = adaptor.device("east-a").transaction()
        tx.clear(pool(POOL), ratio_path())
        outcome = tx.commit()
        self.assertTrue(outcome.committed)
        self.assertEqual(device.ratio(POOL, WEB1), 1)
        self.assertTrue(outcome.revert().committed)
        self.assertEqual(device.ratio(POOL, WEB1), 2)

    def test_a_pending_value_previews_and_refuses_to_qualify(self) -> None:
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
        tx = adaptor.device("east-a").transaction()
        tx.pending(pool(POOL), ["description"], "the address of the cloud load balancer")
        tx.load()
        self.assertEqual(tx.preview().changes[0]["classification"], "pending")
        with self.assertRaises(BigipError) as raised:
            tx.qualify()
        self.assertEqual(raised.exception.code, "bigip.preview.pending")

    def test_converge_changes_only_the_managed_fields(self) -> None:
        device = fixture()
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))})
        tx = adaptor.device("east-a").transaction()
        tx.converge(pool(POOL), {"description": "checkout"}, managed=["description"])
        tx.load()
        changes = tx.preview().changes
        self.assertEqual([c["path"] for c in changes], [["description"]])
        tx = adaptor.device("east-a").transaction()
        tx.converge(pool(POOL), {"description": Pending("a later resource")})
        tx.load()
        self.assertEqual(tx.preview().changes[0]["classification"], "pending")

    def test_a_stored_preview_commits_from_another_adaptor(self) -> None:
        device = fixture()
        planned = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a").transaction("plan-1")
        planned.set(pool(POOL), ratio_path(), 7)
        planned.load()
        stored = planned.stored()
        self.assertEqual(stored["digest"], planned.preview().digest)

        applied = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a").restore(stored)
        self.assertTrue(applied.commit().committed)
        self.assertEqual(device.ratio(POOL, WEB1), 7)

        stale = Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a").restore(stored)
        device.operator_edit(POOL, WEB1, ratio=3)
        with self.assertRaises(StaleError):
            stale.qualify()
        tampered = dict(stored, digest="0" * 64)
        with self.assertRaises(BigipError):
            Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a").restore(tampered)

    def test_a_secret_goes_from_a_resolver_of_the_program_to_the_device(self) -> None:
        device = fixture().verified()
        device.add_monitor(PROBE, 5)
        store = Store()
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.in_memory().secrets(store)
        )
        probe = adaptor.device("east-a").key("ltm/monitor/http", PROBE)
        tx = adaptor.device("east-a").transaction()
        tx.secret(probe, ["password"], SecretToken("probe-v1"))
        tx.load()
        self.assertNotIn("dummy", repr(tx.preview().as_dict()))
        # No record gives the secret that it replaces, so the step has no
        # inverse: the preview says so, and the commit needs an accept.
        [step] = tx.preview().irreversible
        self.assertEqual(step["code"], "bigip.preview.irreversible")
        self.assertIn("password", step["reason"])
        with self.assertRaises(BigipError) as refused:
            tx.commit()
        self.assertEqual(refused.exception.code, "bigip.qualify.irreversible")
        self.assertEqual(store.asked, [])
        tx.accept_irreversible()
        tx.forbid_irreversible()
        with self.assertRaises(BigipError) as forbidden:
            tx.commit()
        self.assertEqual(forbidden.exception.code, "bigip.call.irreversible")
        tx = adaptor.device("east-a").transaction()
        tx.secret(probe, ["password"], SecretToken("probe-v1"))
        tx.accept_irreversible()
        first = tx.commit()
        self.assertTrue(first.committed)
        self.assertTrue(device.has_password(PROBE))
        self.assertEqual(store.asked, ["probe-v1"])

        again = adaptor.device("east-a").transaction()
        again.secret(probe, ["password"], SecretToken("probe-v1"))
        self.assertFalse(again.commit().committed)
        self.assertEqual(store.asked, ["probe-v1"])

        with self.assertRaises(BigipError) as raised:
            first.revert()
        self.assertEqual(raised.exception.code, "bigip.revert.irreversible")

    def test_a_secret_field_takes_only_a_token(self) -> None:
        adaptor = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))})
        probe = adaptor.device("east-a").key("ltm/monitor/http", PROBE)
        tx = adaptor.device("east-a").transaction()
        with self.assertRaises(TypeError) as raised:
            tx.secret(probe, ["password"], "dummy-one")  # type: ignore[arg-type]
        self.assertIn("SecretToken", str(raised.exception))
        self.assertNotIn("dummy-one", str(raised.exception))

    def test_a_secret_needs_a_route_that_carries_it(self) -> None:
        device = fixture()
        device.add_monitor(PROBE, 5)
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.in_memory().secrets(Store())
        )
        probe = adaptor.device("east-a").key("ltm/monitor/http", PROBE)
        tx = adaptor.device("east-a").transaction()
        tx.secret(probe, ["password"], SecretToken("probe-v1"))
        with self.assertRaises(BigipError) as raised:
            tx.commit()
        self.assertEqual(raised.exception.code, "bigip.secret.not-allowed")
        self.assertTrue(all(method == "GET" for method, _ in device.log))


if __name__ == "__main__":
    unittest.main()
