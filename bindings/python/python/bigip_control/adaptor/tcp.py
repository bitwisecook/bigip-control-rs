# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Exact client-side TCP evidence over the native tmsh connection."""

from dataclasses import dataclass
from enum import StrEnum

from bigip_control import Endpoint, _native
from bigip_control.adaptor import Providers
from bigip_control.driver.tmsh import TmshDriver
from bigip_control.profile import DeviceIdentity

__all__ = [
    "TCPConnection",
    "TCPListenerScope",
    "TCPMatch",
    "TCPOwnerScope",
    "TCPSample",
    "TCPTuple",
    "exact_tcp_connection",
    "listener_tcp_connection",
    "owned_tcp_connection",
]


@dataclass(frozen=True)
class TCPTuple:
    """Both exact client-side endpoints, with explicit domains and ports."""

    client: Endpoint
    listener: Endpoint


@dataclass(frozen=True)
class TCPOwnerScope:
    """Full paths of the floating group, local CM device and complete peer set."""

    group: str
    local: str
    members: tuple[str, ...]


@dataclass(frozen=True)
class TCPListenerScope:
    """Exact virtual server and address paths. An omitted owner selects local-only ownership."""

    virtual_server: str
    virtual_address: str
    owner: TCPOwnerScope | None = None


class TCPMatch(StrEnum):
    """Coverage of a complete, exact tuple reply."""

    ABSENT = "absent"
    UNIQUE = "unique"
    AMBIGUOUS = "ambiguous"


@dataclass(frozen=True)
class TCPConnection:
    """One exact row with independently optional server-side legs."""

    client_side: TCPTuple
    translated_source: Endpoint | None
    origin: Endpoint | None


@dataclass(frozen=True)
class TCPSample:
    """Owned evidence with a connection row only for a unique match."""

    device: DeviceIdentity
    query: TCPTuple
    observed_at_unix_ns: int
    match: TCPMatch
    count: int
    connection: TCPConnection | None


def _read(
    driver: TmshDriver,
    expected: DeviceIdentity,
    query: TCPTuple,
    *,
    owner: TCPOwnerScope | None = None,
    listener: TCPListenerScope | None = None,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> TCPSample:
    device, requested, observed_at, match, count, row = _native.read_tcp_connection(
        driver,
        (expected.member, expected.version, expected.build),
        (query.client, query.listener),
        owner=None if owner is None else (owner.group, owner.local, owner.members),
        listener=None if listener is None else (listener.virtual_server, listener.virtual_address),
        providers=providers,
        timeout=timeout,
    )
    connection = None
    if row is not None:
        client_side, translated_source, origin = row
        connection = TCPConnection(TCPTuple(*client_side), translated_source, origin)
    return TCPSample(
        DeviceIdentity(*device), TCPTuple(*requested), observed_at, TCPMatch(match), count, connection,
    )


def exact_tcp_connection(
    driver: TmshDriver,
    expected: DeviceIdentity,
    query: TCPTuple,
    *,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> TCPSample:
    """Read the exact tuple and verify the physical member and build before and after.

    The providers supply login credentials. Give the wait limit in seconds.
    """
    return _read(driver, expected, query, providers=providers, timeout=timeout)


def owned_tcp_connection(
    driver: TmshDriver,
    expected: DeviceIdentity,
    query: TCPTuple,
    scope: TCPOwnerScope,
    *,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> TCPSample:
    """Also verify the reviewed floating group on the protected management carrier."""
    return _read(driver, expected, query, owner=scope, providers=providers, timeout=timeout)


def listener_tcp_connection(
    driver: TmshDriver,
    expected: DeviceIdentity,
    query: TCPTuple,
    scope: TCPListenerScope,
    *,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> TCPSample:
    """Verify the named virtual and address binding around the exact tuple query.

    The scope chooses either local-only or floating ownership. Verify the
    application selector independently when multiple virtuals share an endpoint.
    """
    return _read(driver, expected, query, owner=scope.owner, listener=scope, providers=providers, timeout=timeout)
