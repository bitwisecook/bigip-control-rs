# SPDX-License-Identifier: MIT

import ipaddress
import os
import unittest

from bigip_control import Connection, Providers, TmshDriver
from bigip_control._protocol import result
from bigip_control.adaptor import Adaptor, DriverError
from bigip_control.driver.tmsh import Command, Delivery, Verb, Writer, _delivery


class DeliveryTest(unittest.TestCase):
    def test_a_failure_without_a_known_delivery_is_in_doubt(self):
        for fields, delivery in (
            ({}, Delivery.MAYBE_DELIVERED), ({"delivery": "maybe-delivered"}, Delivery.MAYBE_DELIVERED),
            ({"delivery": "not-sent"}, Delivery.NOT_SENT), ({"delivery": "answered"}, Delivery.ANSWERED),
        ):
            with self.subTest(fields), self.assertRaises(DriverError) as caught:
                result({"error": {"code": "bigip.c.panic", "class": "internal", "message": "fault", **fields}})
            self.assertEqual(_delivery(caught.exception), delivery)


@unittest.skipUnless(
    os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest" or "BIGIP_SSH_FIXTURE_PORT" in os.environ,
    "requires a loopback tmsh fixture",
)
class TmshFixtureTest(unittest.TestCase):
    def test_follow_managed_objects(self):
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
        appliance = Adaptor(driver=driver, providers=providers)
        virtual = appliance.virtual_server("/Tenant/App/checkout").read_configuration()
        destination = virtual.destination
        self.assertEqual(destination.ip, ipaddress.IPv6Address("2001:db8::10"))
        self.assertEqual((destination.route_domain, destination.port), (0, 443))
        self.assertIn("HTTP_REQUEST", virtual.rules[0].source)
        pool = virtual.pool
        self.assertIsNotNone(pool)
        self.assertEqual(pool.name, "backend")
        member, = pool.members
        self.assertEqual(member.endpoint.ip, ipaddress.IPv4Address("192.0.2.21"))
        self.assertEqual(member.endpoint.port, 8443)
        self.assertEqual(pool.monitor_policy.mode, "all_of")
        monitor, = pool.monitors
        self.assertEqual((monitor.monitor_type, monitor.interval, monitor.timeout), ("tcp", 5, 16))

        if os.environ.get("BIGIP_SSH_FIXTURE_RAW_CHANGE") == "1":
            command = Command(Verb.MODIFY, "ltm pool", "/Tenant/App/backend",
                              arguments=["description", "maintained"])
            self.assertEqual(Writer(driver, providers=providers).run(command), "done")
