# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Fields that hold a list, and words that the catalogue does not have."""

import unittest
from pathlib import Path

from bigip_control import Adaptor, ArchiveDriver, Connection
from bigip_control.model import addresses, asm, ltm, sys

ARCHIVE = Path(__file__).parents[4] / "fixtures" / "lists.scf"


class ListTest(unittest.TestCase):
    def setUp(self) -> None:
        driver = ArchiveDriver(Connection.file(ARCHIVE), format="scf")
        self.device = Adaptor.open({"backup": driver}).device("backup")

    def test_an_empty_list_is_not_a_field_that_is_not_set(self) -> None:
        profiles = self.device.load(ltm.ProfileHttp).all(ltm.ProfileHttp)
        cookies = {name: profile.encrypt_cookies for name, profile in profiles.items()}
        self.assertEqual(cookies, {
            "/Common/two-words": ("session", "basket"),
            "/Common/one-word": ("session",),
            "/Common/no-word": (),
        })

    def test_an_open_set_keeps_a_word_that_it_does_not_know(self) -> None:
        [profile] = self.device.load(ltm.ProfileHttp2).all(ltm.ProfileHttp2).values()
        modes = profile.activation_modes
        assert modes is not None
        self.assertEqual(modes, (ltm.ProfileHttp2ActivationModes.ALPN, "h3"))
        self.assertEqual([mode.is_known for mode in modes], [True, False])

    def test_an_item_has_its_type_or_stays_text(self) -> None:
        kind = ltm.MessageRoutingDiameterProfileSession
        [session] = self.device.load(kind).all(kind).values()
        self.assertEqual(session.array_acct_application_id, (3, 4))
        [sshd] = self.device.load(sys.Sshd).all(sys.Sshd).values()
        network = addresses.Network.parse
        for text in ("10.0.0.1", "10.0.0.1/32", "10.1.2.3%5/8", "::1%2",
            "any", "any6%2", "::/0"):
            self.assertEqual(str(network(text)), text)
        self.assertNotEqual(network("10.0.0.1"), network("10.0.0.1/32"))
        self.assertEqual(sshd.allow, (network("10.0.0.0/8"), network("192.0.2.5"), "ALL"))

    def test_a_monitor_has_the_address_and_the_port_of_its_probes(self) -> None:
        target = addresses.ProbeTarget
        [own] = self.device.load(ltm.MonitorTcp).all(ltm.MonitorTcp).values()
        self.assertEqual(own.destination, target(port=addresses.Port(8080)))
        [monitor] = self.device.load(ltm.MonitorHttps).all(ltm.MonitorHttps).values()
        six = monitor.destination
        assert six is not None and six.address is not None
        self.assertEqual((str(six.address), six.port), ("2001:db8::5", 443))
        [one] = self.device.load(ltm.MonitorIcmp).all(ltm.MonitorIcmp).values()
        self.assertEqual(one.destination, target(addresses.parse_address("192.0.2.5"), bare=True))
        for text in ("*:*", "*:80", "*", "192.0.2.5%2:*", "2001:db8::5.*", "2001:db8::5"):
            self.assertEqual(str(target.parse(text)), text)
        for text in ("", "web", "*:http", "192.0.2.5:70000"):
            with self.assertRaises(ValueError, msg=text):
                target.parse(text)

    def test_an_edit_takes_the_items(self) -> None:
        tx = self.device.transaction()
        profile = tx.edit(self.device.key(ltm.ProfileHttp2, "/Common/modes"))
        profile.activation_modes = [ltm.ProfileHttp2ActivationModes.NPN, "h3"]
        self.assertEqual(profile.activation_modes, ("npn", "h3"))
        with self.assertRaises(TypeError):
            profile.activation_modes = "npn"
        attack = tx.edit(self.device.key(asm.PolicyBruteForce, "/Common/shop/login"))
        attack.same_ip_action = "alarm-and-new-page"
        self.assertEqual(attack.same_ip_action, "alarm-and-new-page")


if __name__ == "__main__":
    unittest.main()
