# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Installed Python consumer for bindings/tests/test_tcp_sample.py."""

import asyncio
import sys
import unittest

from bigip_control import Connection, Endpoint
from bigip_control.adaptor import Providers
from bigip_control.adaptor.tcp import (
    TCPListenerScope,
    TCPMatch,
    TCPOwnerScope,
    TCPTuple,
    exact_tcp_connection,
    listener_tcp_connection,
    owned_tcp_connection,
)
from bigip_control.driver.tmsh import TmshDriver
from bigip_control.errors import InvalidError, StaleError, UnsupportedError
from bigip_control.profile import DeviceIdentity


def read_all(authority: str, ca_file: str) -> None:
    https = Connection.https(authority, "reader", ca_file=ca_file)
    driver = TmshDriver(Connection.shell_over_rest(https))

    def credentials(_authority: str, user: str) -> str:
        assert user == "reader"
        return "fixture"

    providers = Providers(credentials=credentials)
    expected = DeviceIdentity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3")
    query = TCPTuple(Endpoint.parse("192.0.2.1%0:51000"), Endpoint.parse("192.0.2.2%0:443"))
    owner = TCPOwnerScope("/Common/floating", "/Common/local", ("/Common/local", "/Common/peer"))
    local = TCPListenerScope("/Common/listener", "/Common/192.0.2.2")
    floating = TCPListenerScope(local.virtual_server, local.virtual_address, owner)
    assertions = unittest.TestCase()

    absent = exact_tcp_connection(driver, expected, query, providers=providers, timeout=5)
    assert absent.match is TCPMatch.ABSENT and absent.count == 0 and absent.connection is None
    ambiguous = owned_tcp_connection(driver, expected, query, owner, providers=providers)
    assert ambiguous.match is TCPMatch.AMBIGUOUS and ambiguous.count == 2 and ambiguous.connection is None
    sample = listener_tcp_connection(driver, expected, query, local, providers=providers)
    selected = listener_tcp_connection(driver, expected, query, floating, providers=providers)
    assert selected.connection is not None
    assert selected.connection.translated_source == Endpoint.parse("198.51.100.10%0:62000")

    with assertions.assertRaises(StaleError) as changed:
        listener_tcp_connection(driver, expected, query, local, providers=providers)
    assert changed.exception.code == "bigip.preview.incomplete-baseline"

    duplicate = TCPOwnerScope(owner.group, owner.local, (owner.local, owner.local))
    with assertions.assertRaises(InvalidError) as invalid:
        owned_tcp_connection(driver, expected, query, duplicate, providers=providers)
    assert invalid.exception.code == "bigip.key.invalid"

    wrong = TCPTuple(Endpoint.parse("/Common/192.0.2.1%0:51000"), query.listener)
    with assertions.assertRaises(InvalidError):
        exact_tcp_connection(driver, expected, wrong, providers=providers)

    async def async_credentials(_authority: str, _user: str) -> str:
        return "fixture"

    with assertions.assertRaises(UnsupportedError):
        exact_tcp_connection(driver, expected, query, providers=Providers(credentials=async_credentials))

    async def refuse_sync_in_loop() -> None:
        with assertions.assertRaises(RuntimeError):
            exact_tcp_connection(driver, expected, query, providers=providers)

    asyncio.run(refuse_sync_in_loop())
    del driver, https, providers
    assert sample.device == expected and sample.query == query
    assert sample.match is TCPMatch.UNIQUE and sample.count == 1 and sample.observed_at_unix_ns > 0
    assert sample.connection is not None
    assert sample.connection.client_side.client == Endpoint.parse("192.0.2.1:51000")
    assert sample.connection.translated_source is None
    assert sample.connection.origin == Endpoint.parse("198.51.100.20:8443")


if __name__ == "__main__":
    read_all(*sys.argv[1:])
    print("TCP evidence verified")
