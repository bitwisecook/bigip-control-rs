# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""From a virtual server through its client SSL profile to its certificate and key."""

import unittest
from datetime import datetime, timezone
from pathlib import Path

from bigip_control import Adaptor, ArchiveDriver, Connection
from bigip_control.errors import NotLoadedError, UnsupportedError
from bigip_control.model import ltm, sys
from bigip_control.model._kinds import Reason

ARCHIVE = Path(__file__).parents[4] / "fixtures" / "tls-path" / "backup.ucs"
FOLLOW = ("profiles.cert_key_chain.cert", "profiles.cert_key_chain.key")


class CertificatePathTest(unittest.TestCase):
    servers: dict[str, ltm.Virtual]

    @classmethod
    def setUpClass(cls) -> None:
        driver = ArchiveDriver(Connection.file(ARCHIVE), format="ucs")
        device = Adaptor.open({"backup": driver}).device("backup")
        cls.servers = device.load(ltm.Virtual, follow=FOLLOW).all(ltm.Virtual)

    def pair(self, name: str) -> tuple[sys.FileSslCert, sys.FileSslKey]:
        [profile] = self.servers[name].profiles.of(ltm.ProfileClientSsl)
        [entry] = profile.cert_key_chain.values()
        assert entry.cert is not None and entry.key is not None
        return entry.cert, entry.key

    def test_a_program_goes_from_a_virtual_server_to_its_certificate_and_key(self) -> None:
        certificate, key = self.pair("/Shop/checkout")
        self.assertIsInstance(certificate, sys.FileSslCert)
        self.assertIsInstance(key, sys.FileSslKey)
        self.assertEqual(certificate.serial_number, "4A0FC301")
        self.assertIs(certificate.matches(key), True)
        self.assertLess(certificate.not_before, certificate.not_after)
        self.assertGreater(certificate.not_after, datetime(2020, 1, 1, tzinfo=timezone.utc))

    def test_a_key_of_another_certificate_does_not_match(self) -> None:
        certificate, key = self.pair("/Shop/mismatch")
        self.assertIs(certificate.matches(key), False)
        with self.assertRaises(TypeError):
            certificate.matches(certificate)

    def test_a_key_with_a_passphrase_is_an_error_and_not_a_no(self) -> None:
        certificate, key = self.pair("/Shop/locked")
        with self.assertRaises(UnsupportedError) as raised:
            certificate.matches(key)
        self.assertEqual(raised.exception.code, "bigip.view.not-readable")

    def test_the_certificate_names_its_users(self) -> None:
        certificate, _ = self.pair("/Shop/checkout")
        profiles = [user.owner for user in certificate.used_by]
        self.assertEqual({type(profile) for profile in profiles}, {ltm.ProfileClientSsl})
        servers = [user.owner for profile in profiles for user in profile.used_by]
        self.assertEqual({s.name for s in servers}, {"/Shop/checkout", "/Shop/locked"})
        self.assertIn(self.servers["/Shop/checkout"], servers)

    def test_each_link_has_its_own_state(self) -> None:
        # The archive names the TCP profile and leaves it out, because BIG-IP supplies it.
        entries = self.servers["/Shop/checkout"].links.profiles
        self.assertEqual(entries["/Common/tcp"].links.profile.reason, Reason.NOT_LOADED)
        ours = entries["/Shop/shop-tls"]
        self.assertIsNone(ours.links.profile.reason)
        self.assertIs(ours.context, ltm.VirtualProfilesContext.CLIENTSIDE)
        with self.assertRaises(NotLoadedError):
            list(self.servers["/Shop/checkout"].profiles)


if __name__ == "__main__":
    unittest.main()
