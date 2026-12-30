# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Exact client-side TCP evidence over the native tmsh connection."""

from __future__ import annotations

from dataclasses import dataclass
from datetime import timedelta
from enum import StrEnum
from ipaddress import ip_address

from bigip_control import Endpoint, _native
from bigip_control.adaptor import Providers
from bigip_control.driver.tmsh import TmshDriver
from bigip_control.profile import DeviceIdentity
from bigip_control.transport.tls import HandshakeObservation, SniMode, SocketEndpoint, _observation

__all__ = [
    "TCPConnection",
    "TCPListenerScope",
    "TLSListenerObservation",
    "TCPMatch",
    "TCPOwnerScope",
    "TCPSample",
    "TCPTuple",
    "exact_tcp_connection",
    "listener_tcp_connection",
    "observe_tls_listener",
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


@dataclass(frozen=True, slots=True)
class TLSListenerObservation:
    """The verified TLS peer and unique TCP row captured on one open connection."""

    handshake: HandshakeObservation
    local: SocketEndpoint
    peer: SocketEndpoint
    listener: TCPListenerScope
    sample: TCPSample


def _sample(record: _native._TCPRecord) -> TCPSample:
    device, requested, observed_at, match, count, row = record
    connection = None
    if row is not None:
        client_side, translated_source, origin = row
        connection = TCPConnection(TCPTuple(*client_side), translated_source, origin)
    return TCPSample(
        DeviceIdentity(*device), TCPTuple(*requested), observed_at, TCPMatch(match), count, connection,
    )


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
    return _sample(_native.read_tcp_connection(
        driver,
        (expected.member, expected.version, expected.build),
        (query.client, query.listener),
        owner=None if owner is None else (owner.group, owner.local, owner.members),
        listener=None if listener is None else (listener.virtual_server, listener.virtual_address),
        providers=providers,
        timeout=timeout,
    ))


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


def observe_tls_listener(
    driver: TmshDriver,
    expected: DeviceIdentity,
    listener: TCPListenerScope,
    *,
    endpoint: str,
    verification_name: str,
    sni: SniMode,
    ca_pem: bytes,
    timeout: timedelta,
    route_domain: int,
    leaf_sha256: bytes | None = None,
    providers: Providers | None = None,
) -> TLSListenerObservation:
    """Verify TLS and attribute the actual socket to one protected listener row.

    Supply the explicit TLS roots and optionally pin the leaf by its 32-byte
    SHA-256 digest. The same deadline covers the handshake and management reads.
    The probe sends no application data. A floating scope requires the complete
    reviewed member set. A missing or ambiguous row raises a typed SDK error.
    If several virtuals share the endpoint, verify application selection separately.
    """
    owner = listener.owner
    handshake, local, peer, sample = _native.observe_tls_listener(
        driver,
        (expected.member, expected.version, expected.build),
        (listener.virtual_server, listener.virtual_address),
        endpoint=endpoint,
        verification_name=verification_name,
        sni=sni,
        ca_pem=ca_pem,
        timeout_ms=timeout // timedelta(milliseconds=1),
        route_domain=route_domain,
        owner=None if owner is None else (owner.group, owner.local, owner.members),
        leaf_sha256=leaf_sha256,
        providers=providers,
    )
    return TLSListenerObservation(
        _observation(handshake),
        SocketEndpoint(ip_address(local[0]), local[1], local[2]),
        SocketEndpoint(ip_address(peer[0]), peer[1], peer[2]),
        listener,
        _sample(sample),
    )
