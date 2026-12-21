# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import copy
import gc
import pickle
import unittest
import weakref
from ipaddress import IPv4Address, IPv6Address, ip_address, ip_network
from pathlib import Path

from bigip_control import ArchiveDriver, Connection
from bigip_control.model import _objects_ltm as ltm
from bigip_control.adaptor import Adaptor, DriverError
from bigip_control.model.addresses import IPv4Destination, Port, destination, scoped_address
from bigip_control.model.objects import (
    BigipObject,
    EditError,
    LinkError,
    NotRecognisedError,
    ObjectNotFoundError,
    ObjectRef,
    PlanBlockedError,
    Reason,
    View,
)

ROOT = Path(__file__).resolve().parents[4]
CONFIGURATION = ROOT / "fixtures/objects/checkout.conf"


def load(*, whole: bool = True) -> View:
    device = Adaptor(driver=ArchiveDriver(Connection.file(CONFIGURATION)), authority="east")
    return device.load("ltm/virtual", follow=["default_pool.members"], whole=whole)


class AddressTest(unittest.TestCase):
    def test_every_part_counts(self):
        web = destination("10.0.0.1", 443, 5)
        self.assertIsInstance(web, IPv4Address)
        self.assertIn(web, ip_network("10.0.0.0/24"))
        self.assertEqual(web, destination("10.0.0.1", 443, 5))
        others = [
            destination("10.0.0.1", 80, 5),
            destination("10.0.0.1", 443),
            destination("10.0.0.1", 443, 0),
            scoped_address("10.0.0.1", 5),
            ip_address("10.0.0.1"),
        ]
        for other in others:
            self.assertNotEqual(web, other)
            self.assertNotEqual(other, web)
        self.assertEqual(len({web, *others}), 6)
        ports = [destination("10.0.0.1", port) for port in (443, 80)]
        self.assertEqual([item.port for item in sorted(ports)], [80, 443])
        self.assertTrue(ports[0] > ports[1] and ports[0] >= ports[1])

    def test_copies_text_and_arithmetic_keep_every_part(self):
        for ip, text in [("10.0.0.1", "10.0.0.1%5:443"), ("2001:db8::1", "2001:db8::1%5.443")]:
            web = destination(ip, 443, 5)
            self.assertEqual(str(web), text)
            self.assertEqual(f"{web}", text)
            for other in (copy.copy(web), copy.deepcopy(web), pickle.loads(pickle.dumps(web))):
                self.assertEqual(other, web)
                self.assertEqual((other.port, other.route_domain), (443, 5))
            following = web + 1
            self.assertEqual((following.port, following.route_domain), (443, 5))
            self.assertEqual(following - 1, web)
            self.assertEqual(web.ip, ip_address(ip))
            self.assertIn(type(web.ip), (IPv4Address, IPv6Address))
            self.assertEqual(web.exploded, ip_address(ip).exploded)
            self.assertEqual(web.reverse_pointer, ip_address(ip).reverse_pointer)
            self.assertEqual(web.packed, ip_address(ip).packed)

    def test_ports(self):
        self.assertTrue(Port(0).is_any)
        self.assertIn(Port(443), range(80, 1024))
        for wrong in (-1, 65536, True):
            with self.assertRaises(ValueError):
                Port(wrong)


class ViewTest(unittest.TestCase):
    def setUp(self):
        self.view = load()
        self.server = self.view.ltm.virtuals["/Shop/checkout"]

    def test_a_chain_reaches_an_address(self):
        members = self.server.default_pool.members
        self.assertEqual(members["/Common/web1:8443"].destination.ip, IPv4Address("10.3.29.10"))
        self.assertEqual(members[0].destination, IPv4Destination("10.3.29.10", 8443))
        self.assertEqual(str(members[2].destination), "2001:db8::99%5.8443")
        self.assertEqual([member.ratio for member in members.values()], [2, 1, 1])
        self.assertEqual(members[0].node.address.ip, IPv4Address("10.3.29.10"))
        self.assertEqual(members[0].parent, self.server.default_pool)
        self.assertEqual(self.server.name.partition, "Shop")
        self.assertIs(self.server.description, None)

    def test_a_link_that_fails_says_why(self):
        broken = self.view.ltm.virtuals["/Shop/checkout_v6"]
        with self.assertRaises(LookupError) as caught:
            hasattr(broken, "default_pool")
        self.assertIsInstance(caught.exception, LinkError)
        self.assertEqual(caught.exception.reason, Reason.NOT_FOUND)
        self.assertEqual(
            str(caught.exception),
            "ltm virtual /Shop/checkout_v6 default_pool -> /Shop/gone: not found",
        )
        self.assertEqual(broken.links.default_pool.path, "/Shop/gone")
        with self.assertRaises(LinkError):
            broken.links.default_pool.optional()
        with self.assertRaises(LinkError) as caught:
            self.server.default_pool.monitors
        self.assertEqual(caught.exception.reason, Reason.NOT_LOADED)
        states = self.server.default_pool.links.monitors
        self.assertEqual([state.reason for state in states], [None, Reason.NOT_LOADED])
        self.assertIn("/Shop/checkout_v6", repr(broken))

    def test_an_unset_link_is_not_a_broken_one(self):
        draft = self.view.draft()
        edit = draft.edit(self.server)
        edit.default_pool = None
        self.assertIsNone(edit.links.default_pool.optional())
        with self.assertRaises(LinkError) as caught:
            edit.default_pool
        self.assertEqual(caught.exception.reason, Reason.NOT_CONFIGURED)

    def test_a_lookup_says_what_it_can_prove(self):
        for view, reason in [(self.view, Reason.NOT_FOUND), (load(whole=False), Reason.NOT_LOADED)]:
            with self.assertRaises(KeyError) as caught:
                view.ltm.pools["/Shop/nowhere"]
            self.assertIsInstance(caught.exception, ObjectNotFoundError)
            self.assertEqual(caught.exception.reason, reason)
            self.assertNotIn("/Shop/nowhere", view.ltm.pools)
            self.assertIsNone(view.ltm.pools.get("/Shop/nowhere"))

    def test_users_include_names_in_code(self):
        green = self.view.ltm.pools["/Shop/green"]
        [use] = green.used_by
        self.assertEqual((use.object.name, use.field, use.in_code), ("/Shop/route", "pool", True))
        self.assertTrue(green.used_by.complete)
        match use.object:
            case ltm.Rule(name):
                self.assertEqual(name, "/Shop/route")
            case _:
                self.fail("an iRule has its own class")
        self.assertFalse(load(whole=False).ltm.pools["/Shop/green"].used_by.complete)

    def test_kinds_without_a_class_are_still_objects(self):
        policy = self.view[ObjectRef("ltm policy", "/Shop/paths")]
        self.assertIs(type(policy), BigipObject)
        self.assertEqual((policy.kind, policy.name), ("ltm policy", "/Shop/paths"))
        self.assertIn(policy, list(self.view))

    def test_objects_belong_to_their_view(self):
        again = self.view.ltm.virtuals["/Shop/checkout"]
        self.assertEqual(again, self.server)
        self.assertEqual(len({again, self.server}), 1)
        other = load()
        self.assertNotEqual(other.ltm.virtuals["/Shop/checkout"], self.server)
        self.assertEqual(other.get(self.server.ref), other.ltm.virtuals["/Shop/checkout"])
        member = self.server.default_pool.members[0]
        self.assertEqual(self.view[member.ref], member)

    def test_the_last_object_releases_the_view(self):
        view = load()
        gone = weakref.ref(view)
        pool = view.ltm.pools["/Shop/blue"]
        del view
        gc.disable()
        try:
            self.assertEqual(pool.name, "/Shop/blue")
            self.assertIsNotNone(gone())
            del pool
            self.assertIsNone(gone(), "reference counts alone must free it")
        finally:
            gc.enable()

    def test_a_driver_that_cannot_load_says_so(self):
        with self.assertRaises(DriverError) as raised:
            Adaptor(driver=ArchiveDriver(Connection.file(CONFIGURATION))).load("ltm/nothing")
        self.assertEqual(raised.exception.code, "bigip.load.unknown")
        self.assertEqual(raised.exception.class_, "invalid")
        self.assertIsNone(raised.exception.classification)
        with self.assertRaises(DriverError):
            Adaptor(driver=ArchiveDriver(Connection.file(CONFIGURATION))).load("ltm/virtual", follow=["poool"])


class DraftTest(unittest.TestCase):
    def setUp(self):
        self.view = load()
        self.pools = self.view.ltm.pools
        self.server = self.view.ltm.virtuals["/Shop/checkout"]
        self.draft = self.view.draft()

    def test_a_rename_reaches_every_user(self):
        self.draft.rename(self.pools["/Shop/blue"], "/Shop/old")
        self.draft.rename(self.view.ltm.nodes["/Common/web1"], "/Common/web9")
        edit = self.draft.edit(self.server)
        self.assertEqual(edit.default_pool.name, "/Shop/old")
        self.assertIn("/Common/web9:8443", edit.default_pool.members)
        self.assertEqual(self.server.default_pool.name, "/Shop/blue")
        self.assertIn("/Shop/old", self.draft.ltm.pools)

    def test_fields_take_native_values(self):
        edit = self.draft.edit(self.server)
        edit.destination = (ip_address("10.2.0.11"), 443)
        self.assertEqual(edit.destination, destination("10.2.0.11", 443))
        edit.destination = destination("10.2.0.11", 443, 5)
        edit.description = "Checkout"
        edit.enabled = False
        self.assertEqual((edit.description, edit.enabled), ("Checkout", False))
        edit.description = None
        self.assertIsNone(edit.description)
        [step] = self.draft.preview().steps
        self.assertEqual(step.settings["destination"].value, destination("10.2.0.11", 443, 5))
        self.assertEqual(set(step.settings), {"destination", "enabled"})

    def test_mistakes_are_refused_where_they_are_made(self):
        edit = self.draft.edit(self.server)
        green = self.pools["/Shop/green"]
        for change in [
            lambda: setattr(edit, "default_pool", self.server),
            lambda: setattr(edit, "destination", ip_address("10.2.0.11")),
            lambda: setattr(edit, "enabled", 3),
            lambda: self.draft.rename(green, "green"),
            lambda: setattr(edit, "default_pool", load().ltm.pools["/Shop/green"]),
            lambda: setattr(edit, "default_pool", self.view.draft().edit(green)),
        ]:
            with self.assertRaises(EditError):
                change()
        with self.assertRaises(TypeError):
            edit.default_pool = "/Shop/green"
        with self.assertRaises(AttributeError):
            edit.defualt_pool = green
        with self.assertRaises(AttributeError):
            edit.default_pool.members[0].destination = destination("10.0.0.1", 1)
        with self.assertRaisesRegex(AttributeError, "draft.edit"):
            self.server.default_pool = green
        with self.assertRaisesRegex(AttributeError, "draft.edit"):
            green.members.add(self.view.ltm.nodes["/Common/web1"], 80)
        self.assertEqual(self.draft.preview().steps, ())

    def test_members_can_be_added_and_removed(self):
        green = self.draft.edit(self.pools["/Shop/green"])
        web1 = self.view.ltm.nodes["/Common/web1"]
        member = green.members.add(web1, 8443, ratio=3)
        self.assertEqual((member.name, member.ratio), ("/Common/web1:8443", 3))
        self.assertEqual(member.destination.ip, IPv4Address("10.3.29.10"))
        del green.members["/Shop/v6:8443"]
        self.assertEqual(list(green.members), ["/Common/web1:8443"])
        with self.assertRaises(KeyError):
            green.members["/Shop/v6:8443"]
        self.assertEqual(len(self.pools["/Shop/green"].members), 1)
        canary = self.draft.add(ltm.Pool, "/Shop/canary", load_balancing_mode="round-robin")
        canary.members.add(web1, 8443)
        edit = self.draft.edit(self.server)
        edit.default_pool = canary
        self.assertEqual(edit.default_pool.members[0].destination.port, 8443)
        self.assertEqual(self.draft.check(), ())

    def test_a_refused_field_leaves_no_part_of_the_new_object(self):
        with self.assertRaises(TypeError):
            self.draft.add(ltm.Pool, "/Shop/canary", load_balancing_mode=object())
        self.assertEqual(self.draft.preview().steps, ())
        self.draft.add(ltm.Pool, "/Shop/canary", load_balancing_mode="round-robin")
        [step] = self.draft.preview().steps
        self.assertEqual(step.object.name, "/Shop/canary")

    def test_an_object_in_use_is_not_deleted(self):
        blue = self.pools["/Shop/blue"]
        self.draft.delete(blue)
        [refusal] = self.draft.check()
        self.assertEqual((refusal.reason, refusal.object), ("in_use", blue.ref))
        self.assertEqual(refusal.users[0].object, self.server.ref)
        self.assertEqual(refusal.users[0].field, "default_pool")
        with self.assertRaises(PlanBlockedError) as caught:
            self.draft.preview()
        self.assertEqual(caught.exception.reason, "refused")
        with self.assertRaises(EditError):
            self.draft.edit(blue).name
        self.draft.edit(self.server).default_pool = self.pools["/Shop/green"]
        self.assertEqual(self.draft.check(), ())

    def test_an_old_name_in_code_stops_a_rename(self):
        self.draft.rename(self.pools["/Shop/green"], "/Shop/new")
        rule = self.view[ObjectRef("ltm rule", "/Shop/route")]
        for move in ([], ["ltm pool"]):
            with self.assertRaises(PlanBlockedError) as caught:
                self.draft.preview(move=move)
            self.assertEqual(caught.exception.reason, "still_named")
            self.assertEqual(caught.exception.objects, (rule.ref,))
        self.draft.reviewed(rule)
        self.assertEqual(len(self.draft.preview().review), 1)

    def test_an_unread_value_does_not_break_the_rest(self):
        record = self.view._record(self.server._at)
        record["values"]["destination"] = "something.new:https"
        with self.assertRaisesRegex(NotRecognisedError, "something.new"):
            self.server.destination
        self.assertTrue(self.server.enabled)


if __name__ == "__main__":
    unittest.main()
