# SPDX-License-Identifier: MIT

import os
import unittest

from bigip_control import Connection, Providers, TmshDriver
from bigip_control._protocol import result
from bigip_control.driver.tmsh import ChangeError, Command, Delivery, Query, Verb, Writer, read


class DeliveryTest(unittest.TestCase):
    def test_a_failure_without_a_known_delivery_is_in_doubt(self):
        for fields, delivery in (
            ({}, Delivery.MAYBE_DELIVERED), ({"delivery": "maybe-delivered"}, Delivery.MAYBE_DELIVERED),
            ({"delivery": "not-sent"}, Delivery.NOT_SENT), ({"delivery": "answered"}, Delivery.ANSWERED),
        ):
            with self.subTest(fields), self.assertRaises(ChangeError) as caught:
                result({"error": {"code": "bigip.c.panic", "class": "internal", "message": "fault",
                                  "detail": {"tmsh": {}}, **fields}})
            self.assertIs(caught.exception.delivery, delivery)


@unittest.skipUnless(
    os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest" or "BIGIP_SSH_FIXTURE_PORT" in os.environ,
    "requires a loopback tmsh fixture",
)
class TmshFixtureTest(unittest.TestCase):
    def test_read_and_change(self):
        if os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest":
            host = os.environ["BIGIP_HOST"]
            authority = f'{host}:{os.environ["BIGIP_REST_PORT"]}'
            connection = Connection.shell_over_rest(Connection.https(
                authority, os.environ["BIGIP_USERNAME"],
                verify_tls=not (host == "127.0.0.1" and os.environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
            ))
            password = os.environ["BIGIP_PASSWORD"]
        else:
            authority = f'127.0.0.1:{os.environ["BIGIP_SSH_FIXTURE_PORT"]}'
            connection = Connection.ssh(authority, "reader", os.environ["BIGIP_SSH_FIXTURE_KNOWN_HOSTS"])
            password = "fixture"
        driver = TmshDriver(connection)
        providers = Providers(credentials=lambda authority, account: password)

        def entry(component, name):
            query = Query(component, f"/Tenant/App/{name}", without_defaults=True)
            found, = read(driver, query, providers=providers).entries
            self.assertEqual(found.name, query.name)
            return found

        virtual = dict(entry("ltm virtual", "checkout").settings)
        self.assertIn("2001:db8::10", virtual["destination"])
        self.assertIn("backend", virtual["pool"])
        self.assertIn("HTTP_REQUEST", entry("ltm rule", "policy").body)
        self.assertIn("192.0.2.21:8443", dict(entry("ltm pool", "backend").settings)["members"])
        self.assertEqual(dict(entry("ltm monitor tcp", "check").settings)["interval"], "5")

        if os.environ.get("BIGIP_SSH_FIXTURE_RAW_CHANGE") == "1":
            command = Command(Verb.MODIFY, "ltm pool", "/Tenant/App/backend",
                              arguments=["description", "maintained"])
            self.assertEqual(Writer(driver, providers=providers).run(command), "done")
