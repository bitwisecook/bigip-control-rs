# SPDX-License-Identifier: MIT

import itertools
import json
import unittest

from bigip_control import ArchiveDriver, BigipError, Connection, InvalidError, RestDriver
from bigip_control.driver.declared import (
    Action, ApplyError, BlockerReason, Comparison, Declaration, DeclarationError, DeclarationReason, Doubt, Fault,
    Member, Outcome, Resource, ResourceAction, _application_read, _check, application, applications, check, compare,
    plan, rehearse,
)
from bigip_control.driver.rest import Response
from bigip_control.transport import Exchange

WEB = Member("tm:ltm:pool", "web")


def shop(description, application="/Common/shop", **settings):
    return Declaration(application, [Resource("tm:ltm:pool", {"name": "web", "description": description})], settings)


class PlanTest(unittest.TestCase):
    def test_a_plan_has_typed_changes_and_an_inverse(self):
        change = plan(shop("before"), shop("after"))
        self.assertIs(change.action, Action.REPLACE)
        step, = change.changes
        self.assertEqual((step.resource, step.action, step.properties), (WEB, ResourceAction.UPDATE, ("description",)))
        self.assertEqual(change.inverse().desired, shop("before"))
        self.assertIs(plan(None, shop("after")).inverse().action, Action.DELETE)
        self.assertIs(plan(shop("after"), shop("after")).action, Action.UNCHANGED)

    def test_a_declaration_that_is_not_valid_is_refused(self):
        for application in ("shop", "/shop", "Common/shop", ""):
            with self.subTest(application), self.assertRaises(ValueError):
                plan(None, shop("after", application))
        with self.assertRaisesRegex(ValueError, "'partition' is not a setting"):
            plan(None, shop("after", partition="Other"))
        def pool(**properties):
            return Declaration("/Common/shop", [Resource("tm:ltm:pool", {"name": "web", **properties})])

        def kind(value):
            return Declaration("/Common/shop", [Resource(value, {"name": "web"})])

        web = pool().resources[0]
        pool_kind = {"kind": "tm:ltm:pool"}
        web_fields = {**pool_kind, "name": "web"}
        path = {"application": "/Common/shop"}
        for previous, desired, reason, fields in (
            (None, None, "no_declaration", {}),
            (shop("after"), shop("after", "/Common/other"), "applications",
             {"previous": "/Common/shop", "desired": "/Common/other"}),
            (shop("after"), shop("after", example=True), "settings", path),
            (None, Declaration("/Common/shop", []), "no_resources", path),
            (None, shop("after", "shop"), "path", {"path": "shop"}),
            (None, shop("after", partition="Other"), "setting", {"field": "partition"}),
            (None, kind("pool"), "kind", {"kind": "pool"}),
            (None, kind("tm:ltm:pool:poolstate"), "response_kind",
             {"kind": "tm:ltm:pool:poolstate", "declared": "tm:ltm:pool"}),
            (None, pool(name="/Common/web"), "name", {**pool_kind, "name": '"/Common/web"'}),
            (None, pool(generation=4), "read_only", {**web_fields, "property": "generation"}),
            (None, pool(partition="Other"), "partition", {**web_fields, "partition": '"Other"'}),
            (None, Declaration("/Common/shop", [web, web]), "duplicate", web_fields),
        ):
            with self.subTest(reason), self.assertRaises(DeclarationError) as raised:
                plan(previous, desired)
            error = raised.exception
            self.assertEqual((error.code, error.reason, error.fields),
                             ("bigip.protocol.invalid-request", DeclarationReason(reason), fields))
        with self.assertRaises(DeclarationError) as raised:
            plan(None, Declaration("/Common/shop", [
                Resource("tm:ltm:monitor:http", {"name": "web", "password": "hunter2"})]))
        self.assertIs(raised.exception.reason, DeclarationReason.SECRET)
        self.assertNotIn("hunter2", f"{raised.exception} {raised.exception.fields}")

    def test_an_object_can_have_other_fields(self):
        def rule(**settings):
            return Declaration("/Common/shop", [Resource("tm:ltm:rule", {"name": "web"}, settings)])

        step, = plan(rule(fromData={"text": "a"}), rule(fromData={"text": "b"})).changes
        self.assertEqual((step.action, step.properties), (ResourceAction.UPDATE, ("fromData",)))
        for field in ("kind", "properties"):
            with self.assertRaises(DeclarationError) as raised:
                plan(None, rule(**{field: "other"}))
            self.assertEqual(raised.exception.fields, {"field": field})
        with self.assertRaises(DeclarationError) as raised:
            plan(None, rule(serviceDiscovery={"password": "hunter2"}))
        self.assertIs(raised.exception.reason, DeclarationReason.SECRET)
        self.assertNotIn("hunter2", str(raised.exception))

    def test_an_application_can_become_empty(self):
        empty = Declaration("/Common/shop", [])
        change = plan(shop("before"), empty)
        self.assertIs(change.changes[0].action, ResourceAction.REMOVE)
        self.assertTrue(rehearse(change).comparison.is_confirmed)
        with self.assertRaises(DeclarationError):
            plan(empty, None).inverse()


class RehearsalTest(unittest.TestCase):
    def test_each_action_runs_in_memory(self):
        for previous, desired, action in (
            (None, shop("after"), Action.CREATE),
            (shop("before"), shop("after"), Action.REPLACE),
            (shop("after"), shop("after"), Action.UNCHANGED),
            (shop("after"), None, Action.DELETE),
        ):
            applied = rehearse(plan(previous, desired))
            self.assertEqual((applied.application, applied.action), ("/Common/shop", action))
            self.assertTrue(applied.comparison is None or applied.comparison.is_confirmed)

    def test_each_failure_has_its_outcome(self):
        change = plan(shop("before"), shop("after"))
        for error, options in (
            (("blocked", "not-sent", "bigip.deploy.blocked"), {"current": shop("other", "/Common/other")}),
            (("refused", "answered", "bigip.read.failed"), {"fault": Fault.REFUSE}),
            (("uncertain", "maybe-delivered", "bigip.read.failed"), {"fault": Fault.LOSE_RESPONSE}),
        ):
            with self.subTest(error), self.assertRaises(ApplyError) as raised:
                rehearse(change, **options)
            found = raised.exception
            self.assertEqual((found.outcome, found.delivery, found.code), (Outcome(error[0]), *error[1:]))
            self.assertEqual(found.application, "/Common/shop")
            self.assertEqual([row.reason for row in found.blockers],
                             [BlockerReason.ABSENT] if error[0] == "blocked" else [])
            self.assertEqual(found.observed is not None, error[0] == "uncertain")


class CompareTest(unittest.TestCase):
    def test_a_saved_response_is_compared(self):
        response = {"name": "/Common/shop", "partition": "Common", "resources": [
            {"kind": "tm:ltm:pool", "properties": {"fullPath": "/Common/shop/web", "description": "other"}}]}
        found = compare(shop("after"), response)
        self.assertEqual(found.application.resources[0].path, "/Common/shop/web")
        self.assertIs(found.comparison.unconfirmed[0].doubt, Doubt.DIFFERENT)
        with self.assertRaises(InvalidError):
            compare(shop("after", "/Common/other"), response)


class MessageTest(unittest.TestCase):
    DEVICE = {"member": "machineId:one", "version": "21.1.0", "build": "0.0.26"}

    def test_each_blocker_and_doubt_has_a_type(self):
        found = _check({
            "device": self.DEVICE, "ready": False,
            "blockers": [
                {"reason": "missing_partition", "partition": "Store", "message": "no Store"},
                {"reason": "missing_resource", "resource": {"kind": WEB.kind, "name": WEB.name}, "message": "no web"},
            ],
            "comparison": {
                "missing": [{"kind": WEB.kind, "name": WEB.name}], "unexpected": [],
                "unconfirmed": [{"kind": WEB.kind, "name": WEB.name, "property": "monitor", "doubt": "not_reported"}],
                "incomplete": True,
            },
        })
        partition, resource = found.blockers
        self.assertEqual((partition.reason, partition.partition, str(partition)),
                         (BlockerReason.MISSING_PARTITION, "Store", "no Store"))
        self.assertEqual((resource.reason, resource.resource), (BlockerReason.MISSING_RESOURCE, WEB))
        self.assertFalse(found.ready or found.comparison.is_confirmed)
        self.assertIs(found.comparison.unconfirmed[0].doubt, Doubt.NOT_REPORTED)
        self.assertTrue(found.comparison.incomplete)
        self.assertTrue(Comparison((), (), ()).is_confirmed)
        self.assertFalse(Comparison((), (), (), incomplete=True).is_confirmed)

    def test_an_absent_application_is_none(self):
        self.assertIsNone(_application_read({"device": self.DEVICE, "application": None}).application)


class DriverTest(unittest.TestCase):
    def test_inventory_keeps_one_peer_and_the_exception_of_the_exchange(self):
        class Appliance(Exchange):
            peers = iter(())
            inventory = b'[{"name": "/Common/shop", "partition": "Common"}]'

            def send(self, request):
                if request.target == "/mgmt/tm/sys/version":
                    body = {"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"},
                        "Build": {"description": "0.0.3"},
                    }}}}}
                elif request.target == "/mgmt/tm/cm/device":
                    body = {"items": [{"selfDevice": True, "machineId": next(self.peers)}]}
                elif self.inventory is None:
                    raise ConnectionError("inventory callback failed")
                else:
                    return Response(200, (), self.inventory)
                return Response(200, (), json.dumps(body).encode())

        exchange = Appliance()
        driver = RestDriver(Connection.exchange(exchange))
        exchange.peers = itertools.chain(["one"], itertools.repeat("other"))
        with self.assertRaises(BigipError) as changed:
            applications(driver)
        self.assertEqual(changed.exception.code, "bigip.device.identity-changed")
        self.assertIsNone(changed.exception.__cause__)

        exchange.peers, exchange.inventory = itertools.repeat("one"), None
        with self.assertRaises(BigipError) as unavailable:
            applications(driver)
        self.assertIsInstance(unavailable.exception.__cause__, ConnectionError)
        self.assertNotIn("inventory callback failed", str(unavailable.exception))

    def test_an_archive_has_no_declarative_api(self):
        archive = ArchiveDriver(Connection.file("bigip.conf"))
        for call in (
            lambda: applications(archive),
            lambda: application(archive, "/Common/shop"),
            lambda: check(archive, plan(None, shop("after"))),
        ):
            with self.assertRaisesRegex(InvalidError, "archive driver"):
                call()


if __name__ == "__main__":
    unittest.main()
