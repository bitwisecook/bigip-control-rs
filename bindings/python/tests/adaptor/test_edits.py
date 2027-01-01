# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The edits of a transaction from Python: clear, pending, converge, secret and stored previews."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from bigip_control import Adaptor, BigipError, InDoubtError, Pending, Connection, PresentCopy, RestDriver, Providers, StaleError, TmshDriver, pool
from bigip_control.secret import SecretLookup, SecretToken, SecretValue
from bigip_control.transport import Exchange, Request, Response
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
    def test_a_preview_names_the_entries_that_stay(self) -> None:
        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(fixture()))}).device("east-a")
        document = f"""
version: 1
application: checkout
owner: payments
components:
  service:
    kind: ltm/pool
    role: edge
    name: {POOL}
    spec: {{members: {{"{WEB1}": {{ratio: 3}}}}}}
"""
        tx = device.workload(document, placement={"edge": "east-a"}, request_id="checkout")
        tx.load(timeout=10)
        self.assertEqual([entry["name"] for entry in tx.preview().preserved], [WEB2])
        self.assertEqual(device.transaction().preview().preserved, [])

    def test_the_inputs_of_an_iapp_give_a_warning(self) -> None:
        class Iapp(Exchange):
            """A device with no iApp service and no AS3, and a folder for the service."""

            def send(self, request: Request) -> Response:
                status = 404 if "/application/service/" in request.target or "~appsvcs" in request.target else 200
                return Response(status, (), b'{"fullPath":"/P"}')

        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(Iapp()))}).device("east-a")
        inputs = SecretToken("inputs", version="v1")
        tx = device.iapp_creation("/P/shop", template=("/P/web", 5), parameters=inputs, owner="payments")
        self.assertEqual(tx.preview().warnings, [])
        tx.load(timeout=10)
        preview = tx.preview()
        self.assertEqual(preview.blockers, [])
        [warning] = preview.warnings
        self.assertEqual(warning["target"], "sys application service /P/shop.app/shop")
        self.assertIn("a double quote or a backslash", warning["reason"])

    def test_the_source_of_a_firewall_rule_is_in_effect_after_the_commit(self) -> None:
        old, new = "/P/partners", "/P/dns-clients"
        for tmsh in (False, True):
            for on_demand in (False, True):
                with self.subTest(tmsh=tmsh, on_demand=on_demand):
                    lab = fixture()
                    lab.add_firewall_policy("/P/edge", [("allow-dns", old), ("other", old)], on_demand)
                    driver = TmshDriver(Connection.fixture(lab)) if tmsh else RestDriver(Connection.exchange(lab))
                    device = Adaptor.open({"east-a": driver}).device("east-a")
                    tx = device.transaction()
                    policy = device.key("security/firewall/policy", "/P/edge")
                    tx.set(policy, ["rules", "allow-dns", "source-address-lists"], [new])
                    outcome = tx.commit(timeout=60)
                    self.assertTrue(outcome.committed)
                    self.assertEqual(lab.enforced_lists("/P/edge", "allow-dns"), [new])
                    self.assertEqual(lab.enforced_lists("/P/edge", "other"), [old])
                    self.assertTrue(outcome.revert(timeout=60).committed)
                    self.assertEqual(lab.enforced_lists("/P/edge", "allow-dns"), [old])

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
        self.assertIsNone(device.present_copy(profile))

    def test_an_edit_of_an_original_can_follow_its_copy(self) -> None:
        lab = fixture()
        lab.add_portal("/P/portal")
        lab.serve("/P/vs", "/P/portal")
        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(lab))}).device("east-a")
        item = device.key("apm/policy/policy-item", "/P/portal_ent")
        profile = device.key("apm/profile/access", "/P/portal")
        first = device.transaction()
        first.activation(profile, "copy")
        first.set(item, ["caption"], "First")
        self.assertTrue(first.commit(timeout=10).committed)
        copy = device.present_copy(profile, timeout=10)
        self.assertIsInstance(copy, PresentCopy)
        self.assertTrue(copy.key.name.startswith("/P/portal_g"))
        self.assertTrue(copy.version)
        second = device.transaction()
        second.follow_copies()
        second.set(item, ["caption"], "Second")
        second.load(timeout=10)
        self.assertTrue(second.preview().is_ready())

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

    def test_a_named_entry_is_added_or_deleted(self) -> None:
        lab = fixture()
        device = Adaptor.open({"east-a": RestDriver(Connection.exchange(lab))}).device("east-a")
        key = pool(POOL)
        members = "ltm/pool/members"
        web3 = key.part(members, "/P/web3:8443")
        self.assertEqual(web3.parent, key)
        self.assertIsNone(key.parent)
        self.assertNotEqual(web3, pool("/P/other").part(members, web3.name))

        # The key of a part from a view names the same member.
        web1 = device.load(keys=[key])[key].members[WEB1].ref
        self.assertEqual(web1, key.part(members, WEB1))
        tx = device.transaction(request_id="members-1")
        tx.add(web3, {"ratio": 5})
        tx.delete(web1)
        tx.load(timeout=10)
        preview = tx.preview()
        self.assertTrue(preview.is_ready())
        owner = {"kind": "ltm/pool", "name": POOL, "parent": None}
        self.assertEqual(
            [change["key"] for change in preview.changes],
            [{"kind": members, "name": name, "parent": owner} for name in (web3.name, WEB1)],
        )
        self.assertTrue(tx.commit(timeout=10).committed)
        self.assertEqual((lab.ratio(POOL, web3.name), lab.ratio(POOL, WEB2)), (5, 1))
        self.assertEqual(set(device.load(keys=[key])[key].members), {WEB2, web3.name})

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

    def test_an_unresolved_secret_does_not_change_the_monitor(self) -> None:
        device = fixture().verified()
        device.add_monitor(PROBE, 5)
        store = Store()
        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(device))}, providers=Providers.in_memory().secrets(store)
        )
        east = adaptor.device("east-a")
        tx = east.transaction()
        tx.secret(east.key("ltm/monitor/http", PROBE), ["password"], SecretToken("absent"))
        tx.accept_irreversible()
        with self.assertRaises(BigipError) as raised:
            tx.commit()
        self.assertEqual(raised.exception.code, "bigip.secret.not-found")
        self.assertEqual(store.asked, ["absent"])
        self.assertFalse(device.has_password(PROBE))

    def test_an_exchange_refusal_keeps_the_secret_out_of_the_exception(self) -> None:
        device = fixture().verified()
        device.add_monitor(PROBE, 5)
        received = []

        class Exchange:
            verifies_tls = True

            def send(self, request: Request) -> Response:
                if request.method == "PATCH" and request.target == "/mgmt/tm/ltm/monitor/http/~P~probe":
                    received.append((request.content, repr(request)))
                    return Response(400, (), b'{"code":400,"message":"invalid password dummy-one"}')
                return device.send(request)

        adaptor = Adaptor.open(
            {"east-a": RestDriver(Connection.exchange(Exchange()))}, providers=Providers.in_memory().secrets(Store())
        )
        east = adaptor.device("east-a")
        tx = east.transaction()
        tx.secret(east.key("ltm/monitor/http", PROBE), ["password"], SecretToken("probe-v1"))
        tx.accept_irreversible()
        with self.assertRaises(BigipError) as raised:
            tx.commit()
        self.assertEqual(raised.exception.code, "bigip.rest.400")
        [(content, shown)] = received
        self.assertIn(b"dummy-one", content)
        self.assertNotIn("dummy-one", shown)
        self.assertNotIn("dummy-one", str(raised.exception))
        self.assertFalse(device.has_password(PROBE))

    def test_a_lost_secret_commit_reply_recovers_without_resolving_again(self) -> None:
        device = fixture().verified()
        device.add_monitor(PROBE, 5)
        store = Store()
        with TemporaryDirectory() as journal:
            drivers = {"east-a": RestDriver(Connection.exchange(device))}
            adaptor = Adaptor.open(drivers, providers=Providers.journal(journal).secrets(store))
            east = adaptor.device("east-a")
            tx = east.transaction()
            tx.secret(east.key("ltm/monitor/http", PROBE), ["password"], SecretToken("probe-v1"))
            tx.accept_irreversible()
            device.fault("PATCH", "/mgmt/tm/transaction/", True)
            with self.assertRaises(InDoubtError) as raised:
                tx.commit()
            self.assertTrue(device.has_password(PROBE))
            resumed = Adaptor.open(drivers, providers=Providers.journal(journal))
            self.assertTrue(resumed.run(raised.exception.run.id).outcome().committed)
            self.assertEqual(store.asked, ["probe-v1"])
            self.assertEqual(device.commits, 1)
            for record in Path(journal).rglob("*"):
                if record.is_file():
                    self.assertNotIn(b"dummy-one", record.read_bytes())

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
