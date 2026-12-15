# SPDX-License-Identifier: MIT

import ipaddress
import os
import unittest

from f5orchestrator.adaptor import Adaptor
from f5orchestrator.drivers import IControlRest, SSH, TMSH


@unittest.skipUnless(
    os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest" or "BIGIP_SSH_FIXTURE_PORT" in os.environ,
    "requires a loopback tmsh fixture",
)
class TmshFixtureTest(unittest.TestCase):
    def test_follow_managed_objects(self):
        if os.environ.get("BIGIP_TMSH_TRANSPORT") == "rest":
            connection = IControlRest(
                os.environ["BIGIP_HOST"], os.environ["BIGIP_USERNAME"], os.environ["BIGIP_PASSWORD"],
                port=int(os.environ["BIGIP_REST_PORT"]),
                verify_tls=not (
                    os.environ["BIGIP_HOST"] == "127.0.0.1" and os.environ.get("BIGIP_REST_TEST_INSECURE") == "1"
                ),
            )
        else:
            connection = SSH(
                "127.0.0.1", "reader", "fixture",
                known_hosts=os.environ["BIGIP_SSH_FIXTURE_KNOWN_HOSTS"],
                port=int(os.environ["BIGIP_SSH_FIXTURE_PORT"]),
            )
        appliance = Adaptor(driver=TMSH(connection))
        virtual = appliance.virtual_server("/Tenant/App/checkout").read_configuration()
        destination = virtual.destination
        self.assertEqual(destination.ip, ipaddress.IPv6Address("2001:db8::10"))
        self.assertEqual((destination.route_domain, destination.port), (0, 443))
        self.assertIn("HTTP_REQUEST", virtual.rules[0].source)
        pool = virtual.pool
        self.assertIsNotNone(pool)
        self.assertEqual(pool.name, "backend")
        member, = pool.named_members
        self.assertEqual(member.endpoint.ip, ipaddress.IPv4Address("192.0.2.21"))
        self.assertEqual(member.endpoint.port, 8443)
        self.assertEqual(pool.monitor_policy.mode, "all_of")
        monitor, = pool.monitors
        self.assertEqual((monitor.monitor_type, monitor.interval, monitor.timeout), ("tcp", 5, 16))
