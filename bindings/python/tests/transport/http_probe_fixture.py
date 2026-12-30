# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Installed Python consumer for the one-shot private HTTPS fixture."""

from dataclasses import FrozenInstanceError, replace
from datetime import timedelta
import sys
import unittest

from bigip_control.errors import IntegrityError, InvalidError
from bigip_control.transport.http_probe import Method, Protocol, Request, TLS, Verified, observe


def check(endpoint: str, ca_pem: str) -> None:
    assertions = unittest.TestCase()
    request = Request(
        endpoint=endpoint, authority="localhost", resource="/health?view=short",
        http_host="service.test", vantage="fixture", scope_revision="scope-v1",
        trust=TLS(ca_pem.encode()), timeout=timedelta(seconds=3),
    )
    evidence = observe(request)
    assert (evidence.endpoint, evidence.peer, evidence.authority) == (endpoint, endpoint, "localhost")
    assert evidence.local and evidence.http_host == "service.test"
    assert (evidence.vantage, evidence.scope_revision) == ("fixture", "scope-v1")
    assert evidence.method is Method.HEAD
    assert evidence.requested_protocol is evidence.observed_protocol is Protocol.HTTP11
    assert evidence.status == 302 and evidence.started_at_ns > 0 and evidence.headers_elapsed_ns > 0
    assert ("server-timing", "backend;dur=2") in evidence.headers
    assert all(name not in {"set-cookie", "location"} for name, _ in evidence.headers)
    trust = evidence.trust
    assert isinstance(trust, Verified) and trust.name == "localhost" and trust.roots_sha256
    assert len(trust.leaf_sha256) == len(trust.roots_sha256) == 32
    with assertions.assertRaises(FrozenInstanceError):
        evidence.peer = "other.test"
    wrong = bytes([trust.leaf_sha256[0] ^ 1]) + trust.leaf_sha256[1:]
    with assertions.assertRaises(IntegrityError) as leaf:
        observe(replace(request, trust=TLS(ca_pem.encode(), wrong)))
    assert leaf.exception.code == "bigip.http.probe-leaf"
    with assertions.assertRaises(IntegrityError) as name:
        observe(replace(request, authority="other.test"))
    assert name.exception.code == "bigip.http.probe-tls"
    for invalid in (
        replace(request, resource="//other.test"),
        replace(request, timeout=timedelta()),
        replace(request, trust=TLS(ca_pem.encode(), b"x")),
        replace(request, protocol=Protocol.HTTP2),
    ):
        with assertions.assertRaises(InvalidError):
            observe(invalid)
    sys.stdout.buffer.write(trust.leaf_sha256 + trust.roots_sha256)


if __name__ == "__main__":
    check(*sys.argv[1:])
