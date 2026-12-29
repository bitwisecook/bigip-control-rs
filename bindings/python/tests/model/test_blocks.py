# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Fields that hold nested blocks."""

import unittest
from pathlib import Path

from bigip_control import Adaptor, ArchiveDriver, BigipError, Connection
from bigip_control.model import apm, ltm, net, sys

ARCHIVE = Path(__file__).parents[4] / "fixtures" / "blocks.scf"


class BlockTest(unittest.TestCase):
    def setUp(self) -> None:
        driver = ArchiveDriver(Connection.file(ARCHIVE), format="scf")
        device = Adaptor.open({"backup": driver}).device("backup")
        self.device = device
        self.view = device.load([ltm.ProfileHttp, net.DnsResolver, net.TunnelsTunnel, apm.PolicyPolicyItem])

    def test_one_block_has_typed_fields_and_links(self) -> None:
        profiles = self.view.all(ltm.ProfileHttp)
        # The file leaves out the block, so each of its fields is unknown.
        plain = profiles["/Common/plain"].explicit_proxy
        assert plain is not None
        with self.assertRaises(BigipError) as raised:
            plain.enabled
        self.assertEqual(raised.exception.code, "bigip.view.not-provided")
        proxy = profiles["/Common/proxy"].explicit_proxy
        assert proxy is not None and proxy.tunnel_name is not None
        self.assertIsInstance(proxy, ltm.ProfileHttpExplicitProxy)
        self.assertIs(proxy.enabled, True)
        self.assertEqual(proxy.host_names, ("proxy.example.com", "proxy.example.net"))
        self.assertEqual(proxy.parent, profiles["/Common/proxy"])
        [use] = proxy.tunnel_name.used_by
        self.assertEqual((use.field, use.owner), ("explicit-proxy.tunnel-name", profiles["/Common/proxy"]))

    def test_blocks_with_names_are_a_mapping_at_each_depth(self) -> None:
        zones = self.view.all(net.DnsResolver)["/Common/names"].forward_zones
        self.assertEqual(list(zones), ["example.com", "example.net"])
        self.assertEqual(list(zones["example.com"].nameservers), ["192.0.2.53:53", "192.0.2.54:53"])

    def test_blocks_without_names_keep_their_order(self) -> None:
        rules = self.view.all(apm.PolicyPolicyItem)["/Common/start"].rules
        found = [(rule.caption, rule.next_item and rule.next_item.name) for rule in rules]
        self.assertEqual(found, [("Successful", "/Common/allow"), ("fallback", "/Common/deny")])

    def test_the_facts_of_an_object_have_its_blocks(self) -> None:
        view = self.device.load(sys.Snmp)
        [snmp] = view.all(sys.Snmp).values()
        disk = snmp.disk_monitors["root"]
        self.assertEqual((disk.path, disk.minspace), ("/", 2000))
        self.assertEqual(snmp.process_monitors["bigd"].max_processes, 1)
        facts = view.observation(snmp.ref)
        [found] = facts.blocks["disk-monitors"]
        self.assertEqual(found.field("path").value, "/")


if __name__ == "__main__":
    unittest.main()
