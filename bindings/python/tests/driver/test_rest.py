# SPDX-License-Identifier: MIT

import json
import os
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from datetime import timezone
from threading import Event

from bigip_control import Connection, InvalidError, Providers, RestDriver, TmshDriver
from bigip_control.driver.rest import (
    InventoryRequest, InventoryScope, Response, Route, inventory, inventory_set, inventory_snapshot,
)
from bigip_control.errors import BigipError
from bigip_control.transport import Exchange


class Appliance(Exchange):
    """A device in this process. It keeps each request that is not for its identity."""

    def __init__(self, delay=0.0):
        self.delay = delay
        self.requests = []

    def send(self, request):
        identity = {
            "/mgmt/tm/sys/version": {"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}}}}}},
            "/mgmt/tm/cm/device": {"items": [{"selfDevice": True, "machineId": "lab"}]},
        }.get(request.target)
        if identity is not None:
            return Response(200, (), json.dumps(identity).encode())
        self.requests.append((request.method, request.target))
        time.sleep(self.delay)
        return Response(200, (("set-cookie", "one"), ("set-cookie", "two")), b'{"ok":true}')


def route(device, template, **options):
    return Route(RestDriver(Connection.exchange(device)), template, **options)


class RestTests(unittest.TestCase):
    def test_a_route_encodes_the_request_and_keeps_the_native_response(self):
        device = Appliance()
        virtual = route(device, "/mgmt/tm/ltm/virtual/{resource-id}")
        response = virtual.get("/Common/example", select=("name", "destination"), top=5)
        self.assertEqual(response.status, 200)
        self.assertEqual(response.headers, (("set-cookie", "one"), ("set-cookie", "two")))
        self.assertEqual((response.content, response.json()), (b'{"ok":true}', {"ok": True}))
        virtual.head("/Common/example")
        virtual.options("/Common/example")
        target = "/mgmt/tm/ltm/virtual/~Common~example"
        method, first = device.requests[0]
        self.assertEqual((method, first.partition("?")[0]), ("GET", target))
        self.assertEqual(first, virtual.request_target(
            "/Common/example", query={"$select": "name,destination", "$top": 5}))
        self.assertEqual(device.requests[1:], [("HEAD", target), ("OPTIONS", target)])

    def test_a_request_that_is_not_valid_is_not_sent(self):
        device = Appliance()
        virtuals = route(device, "/mgmt/tm/ltm/virtual")
        for options in ({"select": "name"}, {"top": 0}, {"top": 3, "query": {"$top": "2"}}):
            with self.assertRaises((TypeError, ValueError)):
                virtuals.get(**options)
        with self.assertRaises(InvalidError):
            route(device, "/mgmt/tm/ltm/nothing").get()
        with self.assertRaisesRegex(InvalidError, "not a raw tmsh operation"):
            shell = Connection.shell_over_rest(Connection.exchange(device))
            Route(TmshDriver(shell), "/mgmt/tm/ltm/virtual").get()
        self.assertEqual(device.requests, [])

    def test_inventory_keeps_typed_fields_and_the_full_generation(self):
        target = (
            "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
            "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"
        )

        class InventoryAppliance(Appliance):
            def send(self, request):
                if request.target != target:
                    return super().send(request)
                self.requests.append((request.method, request.target))
                body = {
                    "kind": "tm:ltm:monitor:http:httpcollectionstate",
                    "totalItems": 1,
                    "items": [{
                        "name": "probe", "fullPath": "/Common/probe", "partition": "Common",
                        "generation": 9_007_199_254_740_993, "interval": 5,
                    }],
                }
                return Response(200, (), json.dumps(body).encode())

        peer = InventoryAppliance()
        result = inventory(
            RestDriver(Connection.exchange(peer)), authority="site", kind="ltm/monitor/http",
            partition="Common", fields=("interval",), page_size=2, max_rows=2,
        )
        self.assertEqual((result.authority, result.member, result.version, result.build),
                         ("site", "machineId:lab", "21.1.0.4", "0.0.3"))
        self.assertEqual(result.read_at.tzinfo, timezone.utc)
        row, = result.observations
        self.assertEqual((row.key.name, row.revision), ("/Common/probe", 9_007_199_254_740_993))
        self.assertEqual(row.field("interval").value, 5)
        self.assertEqual(peer.requests, [("GET", target)])

    def test_snapshot_resolves_links_and_keeps_unseen_targets_unknown(self):
        scope = "&%24filter=partition%20eq%20Common"
        pools = ("/mgmt/tm/ltm/pool?%24select=description%2CfullPath%2Cgeneration%2Cname%2Cpartition"
                 + scope + "&%24top=2&%24skip=0")
        listeners = ("/mgmt/tm/ltm/virtual?%24select=fullPath%2Cgeneration%2Cname%2Cpartition%2Cpool"
                     + scope + "&%24top=3&%24skip=0")

        class SnapshotAppliance(Appliance):
            def send(self, request):
                if request.target == pools:
                    body = {
                        "kind": "tm:ltm:pool:poolcollectionstate", "totalItems": 1,
                        "items": [{"name": "back", "partition": "Common", "fullPath": "/Common/back",
                                   "generation": 9_007_199_254_740_993, "description": "backend"}],
                    }
                elif request.target == listeners:
                    body = {
                        "kind": "tm:ltm:virtual:virtualcollectionstate", "totalItems": 2,
                        "items": [{"name": "front", "partition": "Common", "fullPath": "/Common/front",
                                   "generation": 7, "pool": "/Common/back"},
                                  {"name": "pending", "partition": "Common", "fullPath": "/Common/pending",
                                   "generation": 9, "pool": "/Common/missing"}],
                    }
                else:
                    return super().send(request)
                self.requests.append((request.method, request.target))
                return Response(200, (), json.dumps(body).encode())

        peer = SnapshotAppliance()
        driver = RestDriver(Connection.exchange(peer))
        pool = InventoryRequest("site", "ltm/pool", "Common", ("description",), 2, 2)
        virtual = InventoryRequest("site", "ltm/virtual", "Common", ("default-pool",), 3, 3)
        snapshot = inventory_snapshot(driver, [pool, virtual])
        self.assertEqual((snapshot.view.authority, snapshot.member, snapshot.version, snapshot.build),
                         ("site", "machineId:lab", "21.1.0.4", "0.0.3"))
        self.assertEqual(snapshot.read_at.tzinfo, timezone.utc)
        self.assertEqual(len(snapshot.view.keys()), 3)
        front = snapshot.view.get("ltm/virtual", "/Common/front").ref
        pending = snapshot.view.get("ltm/virtual", "/Common/pending").ref
        back = snapshot.view.get("ltm/pool", "/Common/back").ref
        linked = snapshot.link(front, "default-pool")
        self.assertEqual(linked.target.ref, back)
        self.assertIsNone(linked.reason)
        self.assertEqual(snapshot.view.observation(back).revision, 9_007_199_254_740_993)
        for key, field in ((pending, "default-pool"), (front, "rules")):
            result = snapshot.link(key, field)
            self.assertIsNone(result.target)
            self.assertEqual(result.reason, "not-loaded")
        self.assertEqual(peer.requests, [("GET", pools), ("GET", listeners)])
        with self.assertRaises(BigipError) as duplicate:
            inventory_snapshot(driver, [pool, pool])
        self.assertEqual(duplicate.exception.code, "bigip.inventory.duplicate")
        requests = tuple(peer.requests)
        scan = snapshot.scan("ltm/virtual", partition="Common", fields=())
        all_fields = snapshot.scan("ltm/virtual")
        self.assertTrue(scan.shares_revision(all_fields))
        self.assertFalse(scan.has_coverage)
        saved = snapshot.view
        del driver, snapshot
        self.assertEqual(saved.observation(back).field("description").value, "backend")
        del saved

        first = scan.page(1, timeout=1)
        self.assertIsInstance(first.rows, tuple)
        listener, = first.rows
        self.assertEqual(listener.key, front)
        self.assertEqual(listener.field("default-pool").state, "unread")
        cursor = first.next
        self.assertIsNotNone(cursor)
        del first
        with self.assertRaises(BigipError) as foreign:
            all_fields.page(1, after=cursor)
        self.assertEqual(foreign.exception.code, "bigip.inventory.continuation")
        with self.assertRaises(ValueError):
            scan.page(0, after=cursor)
        with self.assertRaises(ValueError):
            scan.page(1, after=cursor, timeout=-1)
        second = scan.page(1, after=cursor)
        self.assertEqual([row.key for row in second.rows], [pending])
        self.assertIsNone(second.next)
        self.assertEqual(all_fields.page(2).rows[0].field("default-pool").value, "/Common/back")
        self.assertEqual(tuple(peer.requests), requests)

    def test_scoped_refresh_keeps_the_revision_after_an_in_flight_timeout(self):
        target = (
            "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
            "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"
        )
        started = Event()
        release = Event()

        class RefreshAppliance(Appliance):
            generation = 9_007_199_254_740_993
            hold_next = False

            def send(self, request):
                if request.target != target:
                    return super().send(request)
                self.requests.append((request.method, request.target))
                if self.hold_next:
                    self.hold_next = False
                    started.set()
                    if not release.wait(10):
                        raise RuntimeError("test did not release its held exchange")
                body = {
                    "kind": "tm:ltm:monitor:http:httpcollectionstate", "totalItems": 1,
                    "items": [{"name": "probe", "partition": "Common", "fullPath": "/Common/probe",
                               "generation": self.generation, "interval": 5}],
                }
                return Response(200, (), json.dumps(body).encode())

        peer = RefreshAppliance()
        retained = inventory_set(RestDriver(Connection.exchange(peer)), [
            InventoryRequest("site", "ltm/monitor/http", "Common", ("interval",), 2, 2),
        ])
        scope = InventoryScope("ltm/monitor/http", "Common")
        first = retained.snapshot()
        projection = retained.projection(scope)
        self.assertEqual((first.member, first.version, first.build, first.read_at),
                         ("machineId:lab", "21.1.0.4", "0.0.3", projection.read_at))
        old_scan = first.scan(scope.kind, partition=scope.partition)
        retained.refresh([])
        self.assertEqual(peer.requests, [("GET", target)])

        peer.generation += 1
        peer.hold_next = True
        with ThreadPoolExecutor(max_workers=1) as executor:
            pending = executor.submit(retained.refresh, [scope], timeout=1)
            try:
                self.assertTrue(started.wait(5), "the refresh did not reach the native exchange")
                with self.assertRaises(TimeoutError):
                    pending.result(timeout=5)
                preserved = retained.snapshot().scan(scope.kind, partition=scope.partition)
                self.assertTrue(old_scan.shares_revision(preserved))
            finally:
                release.set()

        retained.refresh([scope, scope])
        new_scan = retained.snapshot().scan(scope.kind, partition=scope.partition)
        self.assertFalse(old_scan.shares_revision(new_scan))
        self.assertEqual(peer.requests, [("GET", target)] * 3)
        del retained, first
        self.assertEqual(old_scan.page(2).rows[0].revision, 9_007_199_254_740_993)
        self.assertEqual(new_scan.page(2).rows[0].revision, 9_007_199_254_740_994)

    def test_the_limit_ends_the_wait(self):
        with self.assertRaises(TimeoutError):
            route(Appliance(delay=1.0), "/mgmt/tm/ltm/virtual", timeout=0.05).get()


class LoopbackFixtureTests(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("BIGIP_REST_FIXTURE_PORT"), "run with the loopback HTTPS fixture")
    def test_virtual_routes(self):
        authority = f'127.0.0.1:{os.environ["BIGIP_REST_FIXTURE_PORT"]}'
        driver = RestDriver(Connection.https(authority, "reader", verify_tls=False))
        providers = Providers(credentials=lambda authority, account: "fixture")
        collection = Route(driver, "/mgmt/tm/ltm/virtual", providers=providers)
        response = collection.get(select=("name", "partition", "destination", "pool"), top=10)
        self.assertEqual(response.status, 200)
        self.assertEqual([value for key, value in response.headers if key.lower() == "set-cookie"], ["a=1", "b=2"])
        self.assertEqual(response.json()["items"][0]["name"], "checkout")

        key = "/Tenant/Apps/checkout"
        instance = Route(driver, "/mgmt/tm/ltm/virtual/{resource-id}", providers=providers)
        response = instance.get(key)
        self.assertEqual(response.status, 200)
        self.assertEqual(response.json()["fullPath"], key)
        self.assertTrue(response.content.startswith(b'  {"name": "checkout",'))
        self.assertTrue(response.content.endswith(b"}  "))
        response = collection.options()
        self.assertEqual(response.status, 204)
        self.assertIn(("allow", "GET, OPTIONS"), response.headers)
        self.assertEqual(response.content, b"")
        self.assertEqual(instance.options(key).status, 204)
