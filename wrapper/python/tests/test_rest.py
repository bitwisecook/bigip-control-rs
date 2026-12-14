# SPDX-License-Identifier: MIT

import unittest

from f5orchestrator.rest import RestClient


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
