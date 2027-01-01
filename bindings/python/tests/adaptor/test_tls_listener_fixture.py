# SPDX-License-Identifier: MIT

"""Installed Python consumer of the same-socket TLS listener fixture."""

from datetime import timedelta
from hashlib import sha256
from pathlib import Path
import os
import sys
import unittest

from bigip_control import Connection, Endpoint
from bigip_control.adaptor import Providers
from bigip_control.adaptor.tcp import TCPListenerScope, TCPMatch, TCPOwnerScope, observe_tls_listener
from bigip_control.driver.tmsh import TmshDriver
from bigip_control.errors import IntegrityError, InvalidError
from bigip_control.profile import DeviceIdentity
from bigip_control.transport.tls import SniMode


def verify(endpoint: str, ca_pem: str, roots_sha: str, leaf_sha: str, authority: str, ca_file: str) -> None:
    assert os.environ["PATH"] == ""
    assert Path(ca_file).is_file()

    def management(*, verify_tls: bool = True) -> TmshDriver:
        https = Connection.https(authority, "reader", ca_file=ca_file if verify_tls else None, verify_tls=verify_tls)
        return TmshDriver(Connection.shell_over_rest(https))

    def credentials(_authority: str, user: str) -> str:
        assert user == "reader"
        return "fixture"

    providers = Providers(credentials=credentials)
    driver = management()
    expected = DeviceIdentity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3")
    local = TCPListenerScope("/Common/listener", "/Common/addr")
    owner = TCPOwnerScope("/Common/floating", "/Common/local", ("/Common/local", "/Common/peer"))
    floating = TCPListenerScope(local.virtual_server, local.virtual_address, owner)
    pinned_leaf = bytes.fromhex(leaf_sha)
    assertions = unittest.TestCase()

    def observe(target: TmshDriver, scope: TCPListenerScope, mode: SniMode, pin: bytes = pinned_leaf):
        return observe_tls_listener(
            target, expected, scope, endpoint=endpoint, verification_name="localhost",
            sni=mode, ca_pem=ca_pem.encode(), timeout=timedelta(seconds=3), route_domain=7,
            leaf_sha256=pin, providers=providers,
        )

    for scope, mode in ((local, SniMode.SEND), (floating, SniMode.OMIT)):
        result = observe(driver, scope, mode)
        assert result.listener == scope and result.sample.device == expected
        assert result.handshake.sni is mode and result.handshake.verified_name == "localhost"
        assert result.handshake.trust_roots_sha256.hex() == roots_sha
        assert sha256(result.handshake.leaf_der).digest() == pinned_leaf
        assert result.sample.match is TCPMatch.UNIQUE and result.sample.count == 1
        assert result.sample.observed_at_unix_ns >= result.handshake.started_at_ns
        client = Endpoint.parse(f"{result.local.ip}%7:{result.local.port}")
        listener = Endpoint.parse(f"{result.peer.ip}%7:{result.peer.port}")
        assert result.sample.query.client == client and result.sample.query.listener == listener
        row = result.sample.connection
        assert row is not None
        assert row.origin == Endpoint.parse("198.51.100.20:8443") and row.translated_source is None

    with assertions.assertRaises(IntegrityError) as error:
        observe(driver, local, SniMode.SEND)
    assert error.exception.code == "bigip.connection.evidence"
    with assertions.assertRaises(IntegrityError) as error:
        observe(driver, local, SniMode.SEND, bytes(32))
    assert error.exception.code == "bigip.tls.probe-evidence"
    with assertions.assertRaises(InvalidError) as error:
        observe(driver, local, SniMode.SEND, b"")
    assert error.exception.code == "bigip.tls.probe-input"
    with assertions.assertRaises(IntegrityError) as error:
        observe(management(verify_tls=False), local, SniMode.SEND)
    assert error.exception.code == "bigip.connection.carrier"


if __name__ == "__main__":
    verify(*sys.argv[1:])
    print("TLS listener attribution verified")
