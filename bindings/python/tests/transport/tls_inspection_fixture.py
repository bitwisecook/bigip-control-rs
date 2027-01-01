# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Installed consumer for the shared same-socket TLS and TCP fixture."""

from concurrent.futures import ThreadPoolExecutor
from datetime import timedelta
import sys
import time
import unittest

from bigip_control import Connection, Endpoint
from bigip_control.adaptor import Providers
from bigip_control.adaptor.tcp import TCPMatch, TCPTuple, exact_tcp_connection
from bigip_control.driver.tmsh import TmshDriver
from bigip_control.errors import DeadlineError, IntegrityError, InvalidError
from bigip_control.profile import DeviceIdentity
from bigip_control.transport.tls import SniMode, TLSConnection, inspect_handshake


def check(endpoint: str, ca_pem: str, other_ca: str, admin: str, ca_file: str) -> None:
    https = Connection.https(admin, "reader", ca_file=ca_file)
    driver = TmshDriver(Connection.shell_over_rest(https))

    def credentials(_authority: str, user: str) -> str:
        assert user == "reader"
        return "fixture"

    providers = Providers(credentials=credentials)
    expected = DeviceIdentity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3")
    assertions = unittest.TestCase()
    options = dict(verification_name="localhost", sni=SniMode.SEND, ca_pem=ca_pem.encode(),
                   timeout=timedelta(seconds=5))
    held: list[TLSConnection] = []

    def inspect(conn: TLSConnection) -> TCPTuple:
        held.append(conn)
        assert conn.handshake.sni is SniMode.SEND
        assert conn.handshake.endpoint == endpoint
        with ThreadPoolExecutor(max_workers=1) as other_thread:
            with assertions.assertRaises(InvalidError):
                other_thread.submit(conn.remaining).result()

        def nested(inner: TLSConnection) -> None:
            assert inner.local != conn.local
            assert inner.remaining() > timedelta()
            with assertions.assertRaises(InvalidError):
                conn.remaining()
            held.append(inner)

        inspect_handshake(endpoint, nested, **(options | {"sni": SniMode.OMIT}))
        assert conn.remaining() > timedelta()
        with assertions.assertRaises(InvalidError):
            held[-1].flush()
        with assertions.assertRaises(InvalidError):
            conn.write(b"")
        with assertions.assertRaises(InvalidError):
            conn.read(65537)

        request = b"HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n"
        while request:
            count = conn.write(request)
            assert count > 0
            request = request[count:]
        conn.flush()
        response = b""
        while b"\r\n\r\n" not in response:
            chunk = conn.read(4096 - len(response))
            assert chunk
            response += chunk
        assert response.startswith(b"HTTP/1.1 204 ")
        query = TCPTuple(
            Endpoint.parse(f"{conn.local.ip}%0:{conn.local.port}"),
            Endpoint.parse(f"{conn.peer.ip}%0:{conn.peer.port}"),
        )
        sample = exact_tcp_connection(
            driver, expected, query, providers=providers, timeout=conn.remaining().total_seconds(),
        )
        assert sample.match is TCPMatch.UNIQUE and sample.query == query
        assert sample.connection is not None
        assert sample.connection.origin == Endpoint.parse("198.51.100.20:8443")
        return query

    handshake, query = inspect_handshake(endpoint, inspect, **options)
    assert handshake == held[0].handshake
    assert handshake.leaf_der
    assert query.client == Endpoint.parse(f"{held[0].local.ip}%0:{held[0].local.port}")
    for conn in held:
        with assertions.assertRaises(InvalidError):
            conn.remaining()

    def unexpected(_conn: TLSConnection) -> None:
        raise AssertionError("certificate failure admitted the callback")

    for overrides in (
        {"verification_name": "wrong.example"},
        {"ca_pem": other_ca.encode(), "sni": SniMode.OMIT},
    ):
        with assertions.assertRaises(IntegrityError):
            inspect_handshake(endpoint, unexpected, **(options | overrides))

    refused = RuntimeError("application refused the inspection")

    def reject(conn: TLSConnection) -> None:
        held.append(conn)
        raise refused

    with assertions.assertRaises(RuntimeError) as original:
        inspect_handshake(endpoint, reject, **(options | {"sni": SniMode.OMIT}))
    assert original.exception is refused

    def late(conn: TLSConnection) -> None:
        held.append(conn)
        time.sleep(conn.remaining().total_seconds() + 0.05)
        with assertions.assertRaises(DeadlineError):
            conn.remaining()

    with assertions.assertRaises(DeadlineError) as expired:
        inspect_handshake(endpoint, late, **(options | {"timeout": timedelta(milliseconds=500)}))
    assert expired.exception.code == "bigip.tls.inspection-deadline"
    for conn in held[-2:]:
        with assertions.assertRaises(InvalidError):
            conn.read(1)

    async def asynchronous(_conn: TLSConnection) -> None:
        raise AssertionError("async callback unexpectedly ran")

    with assertions.assertRaises(TypeError):
        inspect_handshake(endpoint, asynchronous, **options)


if __name__ == "__main__":
    check(*sys.argv[1:])
    print("TLS inspection verified")
