# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Verify native TLS observations through the installed Python package."""

from dataclasses import FrozenInstanceError
from datetime import timedelta
from functools import partial
from hashlib import sha256
import os
from pathlib import Path
import socket
import ssl
import sys
from tempfile import TemporaryDirectory
import time
import unittest
from unittest.mock import patch

from bigip_control.errors import DeadlineError, IntegrityError, InvalidError
from bigip_control.transport.tls import SniMode, probe_handshake

_FIXTURES = Path(__file__).resolve().parents[3] / "tests"
with patch.object(sys, "path", [str(_FIXTURES), *sys.path]):
    from test_private_ca import authority, serve
    from test_tls_handshake import ProbeRecorder


class HandshakeTests(unittest.TestCase):
    def test_exact_leaf_and_trust_with_and_without_sni(self):
        requests, names = [], []
        with TemporaryDirectory() as work:
            folder = Path(work)
            issuer, other = authority(folder, "probe trust root"), authority(folder, "other root")
            ca_pem = issuer[0].read_bytes()
            untrusted = other[0].read_bytes()
            handler = partial(ProbeRecorder, requests)
            with serve(folder, issuer, handler,
                       sni_callback=lambda _socket, name, _context: names.append(name)) as port:
                endpoint = f"127.0.0.1:{port}"
                leaf = ssl.PEM_cert_to_DER_cert((folder / "site.pem").read_text())
                root = ssl.PEM_cert_to_DER_cert(ca_pem.decode())
                trust = sha256(sha256(root).digest()).digest()
                args = dict(ca_pem=ca_pem, timeout=timedelta(seconds=3))

                with patch.dict(os.environ, PATH=""):
                    before = time.time_ns()
                    for mode in SniMode:
                        observed = probe_handshake(endpoint, verification_name="localhost", sni=mode, **args)
                        self.assertEqual((observed.endpoint, observed.verified_name), (endpoint, "localhost"))
                        self.assertIs(observed.sni, mode)
                        self.assertLessEqual(before, observed.started_at_ns)
                        self.assertLessEqual(observed.started_at_ns, time.time_ns())
                        self.assertEqual(observed.leaf_der, leaf)
                        self.assertEqual(observed.trust_roots_sha256, trust)
                        with self.assertRaises(FrozenInstanceError):
                            observed.leaf_der = b""

                    for name, roots in (("other.example", ca_pem), ("localhost", untrusted)):
                        with self.assertRaises(IntegrityError) as caught:
                            probe_handshake(endpoint, verification_name=name, sni=SniMode.OMIT,
                                            ca_pem=roots, timeout=timedelta(seconds=3))
                        self.assertEqual(caught.exception.code, "bigip.transport.certificate")
                    for address, timeout in (("localhost:443", timedelta(seconds=3)),
                                             (endpoint, timedelta(microseconds=100))):
                        with self.assertRaises(InvalidError):
                            probe_handshake(address, verification_name="localhost", sni=SniMode.OMIT,
                                            ca_pem=ca_pem, timeout=timeout)

            self.assertEqual(names, ["localhost", None, None, None])
            self.assertEqual(requests, [])

    def test_stalled_listener_times_out(self):
        with TemporaryDirectory() as work, socket.socket() as listener:
            root, _ = authority(Path(work), "probe trust root")
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            with patch.dict(os.environ, PATH=""), self.assertRaises(DeadlineError) as caught:
                probe_handshake(f"127.0.0.1:{listener.getsockname()[1]}", verification_name="localhost",
                                sni=SniMode.SEND, ca_pem=root.read_bytes(),
                                timeout=timedelta(milliseconds=100))
            self.assertEqual(caught.exception.code, "bigip.tls.probe-timeout")
