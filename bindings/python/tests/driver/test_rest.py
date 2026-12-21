# SPDX-License-Identifier: MIT

import os
import unittest

from bigip_control.driver.rest import RestClient


class Session:
    def __init__(self):
        self.requests = []

    def inspect(self, method, template, parameters, query):
        self.requests.append((method, template, parameters, dict(query)))
        return 200, [("set-cookie", "one"), ("set-cookie", "two")], b'{"ok":true}'


class RestTests(unittest.TestCase):
    def test_bound_route_uses_native_values(self):
        session = Session()
        client = RestClient(session)
        path = "/mgmt/tm/ltm/virtual/{resource-id}"
        route = client[path]
        response = route.get("/Common/example", select=("name", "destination"), top=5)
        self.assertEqual(session.requests[0], (
            "GET", path, ["/Common/example"], {"$select": "name,destination", "$top": "5"},
        ))
        self.assertEqual(response.status, 200)
        self.assertEqual(response.headers, (("set-cookie", "one"), ("set-cookie", "two")))
        self.assertEqual(response.json(), {"ok": True})
        route.head("/Common/example")
        route.options("/Common/example")
        self.assertEqual([method for method, *_ in session.requests], ["GET", "HEAD", "OPTIONS"])

    def test_invalid_queries_fail_before_io(self):
        session = Session()
        route = RestClient(session)["/mgmt/tm/ltm/virtual"]
        for options in ({"select": "name"}, {"top": 0}, {"top": 3, "query": {"$top": "2"}}):
            with self.assertRaises((TypeError, ValueError)):
                route.get(**options)
        self.assertEqual(session.requests, [])


class LoopbackFixtureTests(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("BIGIP_REST_FIXTURE_PORT"), "run with the loopback HTTPS fixture")
    def test_virtual_routes(self):
        from bigip_control import Connection, Providers, RestDriver, adaptor, estate

        authority = f'127.0.0.1:{os.environ["BIGIP_REST_FIXTURE_PORT"]}'
        driver = RestDriver(Connection.https(authority, "reader", verify_tls=False))
        providers = Providers(credentials=lambda authority, account: "fixture")
        appliance = adaptor.Adaptor(driver=driver, providers=providers)
        collection = appliance.rest["/mgmt/tm/ltm/virtual"]
        response = collection.get(select=("name", "partition", "destination", "pool"), top=10)
        self.assertEqual(response.status, 200)
        self.assertEqual([value for key, value in response.headers if key.lower() == "set-cookie"], ["a=1", "b=2"])
        self.assertEqual(response.json()["items"][0]["name"], "checkout")

        key = "/Tenant/Apps/checkout"
        instance = appliance.rest["/mgmt/tm/ltm/virtual/{resource-id}"]
        response = instance.get(key)
        self.assertEqual(response.status, 200)
        self.assertEqual(response.json()["fullPath"], key)
        self.assertTrue(response.content.startswith(b'  {"name": "checkout",'))
        self.assertTrue(response.content.endswith(b"}  "))
        response = collection.options()
        self.assertEqual(response.status, 204)
        self.assertIn(("allow", "GET, OPTIONS"), response.headers)
        self.assertEqual(response.content, b"")

        inspected = estate.inspect_rest(
            driver, "OPTIONS", "/mgmt/tm/ltm/virtual/{resource-id}", parameters=(key,), providers=providers,
        )
        self.assertEqual(inspected["status"], 204)
        self.assertIn(["allow", "GET, OPTIONS"], inspected["headers"])
