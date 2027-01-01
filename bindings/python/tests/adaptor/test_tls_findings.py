# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

import json
from pathlib import Path
import unittest

from bigip_control import Adaptor, ArchiveDriver, Connection, RestDriver, transport
from bigip_control.tls import (
    CipherGroup, CipherSuites, SslSide, certificate_findings, ssl_profile_findings,
)


FIXTURES = Path(__file__).resolve().parents[4] / "fixtures/tls"
KINDS = (
    "sys/file/ssl-cert", "ltm/profile/client-ssl", "ltm/profile/server-ssl",
    "ltm/cipher/group", "ltm/cipher/rule",
)


class FindingsExchange(transport.Exchange):
    def __init__(self):
        self.replies = json.loads((FIXTURES / "replies.json").read_text())
        self.reads = 0

    def send(self, request):
        assert request.method == "GET" and not request.content
        target = request.target.split("?", 1)[0]
        self.reads += 1
        return transport.Response(200, (), json.dumps(self.replies[target]).encode())


class TlsFindingsTest(unittest.TestCase):
    def test_reads_bundle_and_effective_profiles_without_new_requests(self):
        wire = FindingsExchange()
        driver = RestDriver(Connection.exchange(wire))
        with Adaptor.open({"archive": driver}) as adaptor:
            view = adaptor.device("archive").load(KINDS)
            before = wire.reads
            certificates = certificate_findings(view)
            profiles = ssl_profile_findings(view)
            self.assertGreater(before, 0)
            self.assertEqual(wire.reads, before)
        self.assertEqual(len(certificates.certificates), 4)
        self.assertEqual(certificates.unread, ())
        leaf, issuer = certificates.certificates[1:3]
        self.assertEqual(leaf.path, "/Common/www.crt")
        self.assertEqual(leaf.position, 1)
        self.assertEqual(issuer.path, leaf.path)
        self.assertEqual(issuer.position, 2)
        self.assertEqual(leaf.expires_unix_ns, 1_804_895_999_000_000_000)
        self.assertEqual((leaf.key.algorithm, leaf.key.bits, leaf.key.curve), ("ec", 256, "prime256v1"))
        self.assertEqual((issuer.key.algorithm, issuer.key.bits, issuer.key.curve), ("rsa", 3072, None))

        by_path = {profile.path: profile for profile in profiles}
        self.assertEqual(len(by_path), 6)
        self.assertEqual(by_path["/Shop/legacy"].ciphers, CipherSuites("ECDHE:!RC4"))
        pqc = by_path["/Shop/pqc"]
        self.assertEqual(pqc.ciphers, CipherGroup("/Common/pqc"))
        self.assertEqual(pqc.post_quantum_groups, ("X25519MLKEM768",))
        self.assertEqual(by_path["/Shop/pqc-without-tls13"].ciphers, pqc.ciphers)
        self.assertEqual(by_path["/Shop/pqc-without-tls13"].post_quantum_groups, ())
        self.assertIs(by_path["/Shop/to-origin"].side, SslSide.SERVERSIDE)

    def test_saved_files_without_certificate_data_and_unknown_parent(self):
        saved = (FIXTURES / "bigip.conf").read_bytes() + b"""
ltm profile client-ssl /Shop/unknown {
    defaults-from /Shop/unread-parent
}
"""
        driver = ArchiveDriver(Connection.bytes("saved.scf", saved), format="scf")
        with Adaptor.open({"saved": driver}) as adaptor:
            view = adaptor.device("saved").load(KINDS)
        certificates = certificate_findings(view)
        self.assertEqual(certificates.certificates, ())
        self.assertEqual(
            [unread.path for unread in certificates.unread],
            ["/Common/legacy.crt", "/Common/www.crt", "/Shop/api.crt"],
        )
        profile = next(profile for profile in ssl_profile_findings(view) if profile.path == "/Shop/unknown")
        self.assertIsNone(profile.ciphers)
        self.assertIsNone(profile.post_quantum_groups)
