# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import io
import tarfile
import tempfile
import unittest
from ipaddress import IPv6Address
from pathlib import Path

from bigip_control import Adaptor, ArchiveDriver, Connection, Endpoint
from bigip_control.model import ltm, parse_monitor_policy
from bigip_control.model.objects import View


class ModelTests(unittest.TestCase):
    def test_parse_monitor_policy(self) -> None:
        policy = parse_monitor_policy("min 1 of { /Common/Checkout/tcp /Common/https }")
        self.assertEqual(policy.mode, "at_least")
        self.assertEqual(policy.minimum, 1)
        self.assertEqual(policy.monitors, ("/Common/Checkout/tcp", "/Common/https"))
        inherited = parse_monitor_policy("default")
        self.assertEqual(inherited.mode, "inherit")
        self.assertIsNone(inherited.minimum)
        self.assertEqual(inherited.monitors, ())

    def test_an_endpoint_keeps_its_route_domain_and_its_host_name(self) -> None:
        listener = Endpoint.parse("/Common/App/[2001:db8::10%0]:any")
        self.assertEqual(listener.ip, IPv6Address("2001:db8::10"))
        self.assertEqual((listener.partition, listener.folder.parent), ("Common", "/Common"))
        self.assertIn("%0", listener.to_wire())
        self.assertEqual(str(Endpoint.parse("[2001:db8::10%0]:any")), "[2001:db8::10%0]:any")
        self.assertEqual(Endpoint.parse("backend.example.net").hostname, "backend.example.net")


class ArchiveTests(unittest.TestCase):
    def test_a_link_resolves_between_the_members_of_an_archive(self) -> None:
        members = (
            ("config/bigip.conf", "ltm virtual /Tenant/App/vs {\n pool /Tenant/App/pool\n}\n"),
            ("config/partitions/Tenant/bigip.conf", "ltm pool /Tenant/App/pool {\n members { 192.0.2.21:443 { } }\n}\n"),
        )
        with tempfile.TemporaryDirectory() as temporary:
            for archive_format in ("scf", "ucs", "qkview"):
                with self.subTest(format=archive_format):
                    archive = Path(temporary) / f"fixture.{archive_format}"
                    if archive_format == "scf":
                        archive.write_text("".join(text for _, text in members), encoding="utf-8")
                    else:
                        with tarfile.open(archive, "w:gz") as package:
                            for path, text in members:
                                content = text.encode()
                                member = tarfile.TarInfo(path)
                                member.size = len(content)
                                package.addfile(member, io.BytesIO(content))
                    driver = ArchiveDriver(Connection.file(archive), format=archive_format)
                    device = Adaptor.open({"east": driver}).device("east")
                    loaded = device.load("ltm/virtual", "/Tenant/App/vs", follow=["default-pool"])
                    link = View.from_observations(loaded).ltm.virtuals["/Tenant/App/vs"].links.default_pool
                    self.assertIsNone(link.reason)
                    self.assertEqual(link.path, "/Tenant/App/pool")
                    pool = ltm.Pool(loaded.get(device.key("ltm/pool", "/Tenant/App/pool")))
                    self.assertEqual(len(pool.members), 1)


if __name__ == "__main__":
    unittest.main()
