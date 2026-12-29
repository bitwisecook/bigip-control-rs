# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The generated classes of ``bigip_control.model``, over a fixture device."""

import importlib
import unittest
from pathlib import Path

from bigip_control import Adaptor, ArchiveDriver, Connection, RestDriver, pool
from bigip_control._native import interface_digest
from bigip_control.errors import NotFoundError, NotLoadedError
from bigip_control.model import _catalogue, gtm, ltm, net
from bigip_control.model._kinds import Reason
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
WEB2 = "/P/web2:8443"


def opened() -> tuple[FixtureDevice, object]:
    device = FixtureDevice.with_pool(POOL, [(WEB1, 2), (WEB2, 3)])
    return device, Adaptor.open({"east-a": RestDriver(Connection.exchange(device))}).device("east-a")


class GeneratedClassesTest(unittest.TestCase):
    def test_vlan_group_keeps_typed_tunnels_and_exposes_mixed_member_targets(self) -> None:
        fixture = Path(__file__).parents[4] / "fixtures/objects/vlan-group-members.scf"
        driver = ArchiveDriver(Connection.file(str(fixture)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            key = device.key(net.VlanGroup, "/Common/mixed")
            group = device.load(keys=[key], follow=["members"]).get(key)
            self.assertIsInstance(group, net.VlanGroup)
            tunnel, = group.members
            self.assertIsInstance(tunnel, net.TunnelsTunnel)
            self.assertEqual(tunnel.key, 801)
            self.assertEqual([link.get() for link in group.links.members], [tunnel])

            vlan, same_tunnel = group.member_targets
            self.assertIsInstance(vlan, net.Vlan)
            self.assertEqual((vlan.name, vlan.tag), ("/Common/application", 230))
            self.assertEqual(same_tunnel, tunnel)
            self.assertEqual([link.get() for link in group.links.member_targets], [vlan, tunnel])

    def test_a_class_reads_typed_fields_of_an_observation(self) -> None:
        _, device = opened()
        view = device.load(keys=[pool(POOL)])
        checkout = view[pool(POOL)]
        self.assertEqual(checkout.name, POOL)
        self.assertEqual(checkout.load_balancing_mode, "round-robin")
        self.assertIsNone(checkout.description)
        self.assertEqual(sorted(checkout.members), [WEB1, WEB2])
        member = checkout.members[WEB1]
        self.assertIsInstance(member, ltm.PoolMember)
        self.assertEqual(member.ratio, 2)
        self.assertEqual(checkout.members[WEB2].ratio, 3)
        self.assertEqual(member.links.node.name, "/P/web1")
        self.assertEqual(member.links.node.reason, Reason.NOT_LOADED)
        with self.assertRaises(NotLoadedError):
            member.node
        self.assertEqual(view.get(ltm.Pool, POOL), checkout)
        self.assertEqual(list(view), [checkout])

    def test_a_field_that_the_load_did_not_read_is_an_error_not_none(self) -> None:
        _, device = opened()
        checkout = device.load(keys=[pool(POOL)])[pool(POOL)]
        self.assertEqual(checkout.field_state("traffic-acceleration-status").state, "unread")
        with self.assertRaises(NotLoadedError) as raised:
            checkout.traffic_acceleration_status
        self.assertEqual(raised.exception.code, "bigip.view.not-loaded")

    def test_classes_have_slots_and_no_dynamic_attributes(self) -> None:
        _, device = opened()
        checkout = device.load(keys=[pool(POOL)])[pool(POOL)]
        with self.assertRaises(AttributeError):
            checkout.load_balancing_mode = "ratio-member"  # type: ignore[misc]
        with self.assertRaises(AttributeError):
            checkout.no_such_field = 1  # type: ignore[attr-defined]
        for cls in (ltm.Pool, ltm.PoolEdit, ltm.PoolMember):
            self.assertFalse(hasattr(cls, "__getattr__"), cls)
            self.assertNotIn("__dict__", dir(cls), cls)

    def test_a_kind_or_an_object_that_was_not_read_is_an_error_and_not_empty(self) -> None:
        _, device = opened()
        view = device.load(keys=[pool(POOL)])
        with self.assertRaises(NotLoadedError):
            view.all(ltm.Virtual)
        with self.assertRaises(NotLoadedError):
            view.get(ltm.Pool, "/P/other")
        gone = pool("/P/gone")
        view = device.load(keys=[pool(POOL), gone])
        self.assertIsNone(view.get(gone))
        self.assertNotIn(gone, view)
        with self.assertRaises(NotFoundError):
            view[gone]

    def test_a_load_takes_classes_and_the_python_names_of_fields(self) -> None:
        _, device = opened()
        view = device.load(ltm.Pool, POOL)
        checkout = view.get(ltm.Pool, POOL)
        self.assertEqual(view[device.key(ltm.Pool, POOL)], checkout)
        archive = Path(__file__).parents[4] / "fixtures" / "archive-objects.scf"
        device = Adaptor.open({"a": Connection.file(archive)}).device("a")
        view = device.load([ltm.Virtual, gtm.WideipA], follow=["default_pool"])
        [wide_ip] = view.all(gtm.WideipA).values()
        self.assertEqual(list(wide_ip.pools), ["/Tenant/App/dns"])
        rule = view.get(ltm.Virtual, "/Tenant/App/checkout").default_pool.monitor
        [monitor] = rule.monitors
        self.assertIsInstance(monitor, ltm.MonitorTcp)
        self.assertEqual((str(rule), rule.minimum), (monitor.name, None))

    def test_a_transaction_edits_an_object_and_gives_back_what_it_sets(self) -> None:
        fixture, device = opened()
        checkout = device.load(keys=[pool(POOL)])[pool(POOL)]
        tx = device.transaction()
        edit = tx.edit(checkout)
        self.assertIsInstance(edit, ltm.PoolEdit)
        self.assertIsNone(edit.members["web1:8443"].ratio)
        edit.members["web1:8443"].ratio = 9
        self.assertEqual(edit.members[WEB1].ratio, 9)
        edit.members[WEB1].clear_ratio()
        self.assertIsNone(edit.members[WEB1].ratio)
        edit.members[WEB1].ratio = 4
        self.assertTrue(tx.commit().committed)
        self.assertEqual(fixture.ratio(POOL, WEB1), 4)

    def test_an_edit_takes_a_known_word_and_a_boolean_for_a_switch(self) -> None:
        _, device = opened()
        tx = device.transaction()
        edit = tx.edit(device.key(ltm.Virtual, "/P/web"))
        edit.source_port = "preserve-strict"
        self.assertIs(edit.source_port, ltm.VirtualSourcePort.PRESERVE_STRICT)
        with self.assertRaisesRegex(ValueError, "change, preserve, preserve-strict"):
            edit.source_port = "keep"
        edit.enabled = False
        self.assertIs(edit.enabled, False)
        with self.assertRaises(TypeError):
            edit.enabled = "disabled"
        self.assertFalse(ltm.VirtualSourcePort("random").is_known)
        with self.assertRaisesRegex(TypeError, "cannot change"):
            tx.edit(device.key("ltm/profile/mapt", "/P/x"))

    def test_a_link_refuses_an_object_of_another_kind(self) -> None:
        fixture, device = opened()
        fixture.add_listener("/P/web", "192.0.2.10:443")
        web = device.key("ltm/virtual", "/P/web")
        view = device.load(keys=[pool(POOL), web])
        tx = device.transaction()
        edit = ltm.VirtualEdit(tx, web)
        for wrong in (view[web], web):
            with self.assertRaisesRegex(TypeError, "default-pool takes ltm/pool, not ltm/virtual"):
                edit.default_pool = wrong  # type: ignore[assignment]
        tx.load()
        self.assertEqual(tx.preview().changes, [])
        for right in (view[pool(POOL)], pool(POOL), POOL):
            tx = device.transaction()
            ltm.VirtualEdit(tx, web).default_pool = right  # type: ignore[assignment]
            tx.load()
            [change] = tx.preview().changes
            self.assertEqual(change["edit"]["value"], POOL)

    def test_an_edit_class_sets_and_clears_through_the_transaction(self) -> None:
        fixture, device = opened()
        tx = device.transaction()
        edit = ltm.PoolEdit(tx, pool(POOL))
        edit.members[WEB1].ratio = 7
        edit.members[WEB2].clear_ratio()
        with self.assertRaises(TypeError):
            edit.description = None  # type: ignore[assignment]
        with self.assertRaises(AttributeError):
            edit.descripton = "typo"  # type: ignore[attr-defined]
        self.assertTrue(tx.commit().committed)
        self.assertEqual(fixture.ratio(POOL, WEB1), 7)
        self.assertEqual(fixture.ratio(POOL, WEB2), 1)

    def test_an_edit_of_a_pool_field_is_in_the_preview(self) -> None:
        # The fixture device writes only members, so this checks the preview.
        _, device = opened()
        tx = device.transaction()
        ltm.PoolEdit(tx, pool(POOL)).description = "checkout"
        tx.load()
        self.assertEqual([c["path"] for c in tx.preview().changes], [["description"]])

    def test_a_field_that_the_device_sets_has_no_edit(self) -> None:
        self.assertIn("fw_active", vars(ltm.Virtual))
        self.assertNotIn("fw_active", vars(ltm.VirtualEdit))
        self.assertIn("load_balancing_mode", vars(ltm.PoolEdit))
        self.assertIn("clear_load_balancing_mode", vars(ltm.PoolEdit))
        self.assertEqual((ltm.Pool.KIND, ltm.PoolEdit.KIND), ("ltm/pool", "ltm/pool"))
        self.assertEqual(ltm.Pool.ACCESS, "manage")

    def test_every_generated_module_imports_and_matches_its_stub(self) -> None:
        self.assertEqual(_catalogue.CATALOGUE, interface_digest())
        folder = Path(ltm.__file__).parent
        for name in _catalogue.MODULES:
            module = importlib.import_module(f"bigip_control.model.{name}")
            stub = (folder / f"{name}.pyi").read_text()
            for exported in module.__all__:
                self.assertIn(f"class {exported}(", stub, f"{name}.{exported}")

    def test_the_older_draft_takes_a_generated_class(self) -> None:
        import warnings

        from bigip_control.model import _objects_ltm
        from tests.model.test_objects import load

        with warnings.catch_warnings():
            warnings.simplefilter("ignore", DeprecationWarning)
            draft = load().draft()
        canary = draft.add(ltm.Pool, "/Shop/canary", load_balancing_mode="round-robin")
        self.assertIsInstance(canary, _objects_ltm.Pool)
        with self.assertRaises(TypeError):
            draft.add(ltm.Snatpool, "/Shop/nowhere")


if __name__ == "__main__":
    unittest.main()
