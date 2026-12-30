# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Collect verified TLS evidence from a serving listener."""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass, field
from datetime import timedelta
from enum import StrEnum
import inspect
from ipaddress import IPv4Address, IPv6Address, ip_address
from typing import TypeVar

from bigip_control import _native
from bigip_control._calls import is_async

__all__ = [
    "HandshakeObservation", "SniMode", "SocketEndpoint", "TLSConnection",
    "inspect_handshake", "probe_handshake",
]

_T = TypeVar("_T")
_ObservationRecord = tuple[str, str, str, int, bytes, bytes]


def _observation(record: _ObservationRecord) -> HandshakeObservation:
    address, name, mode, started_at, roots, leaf = record
    return HandshakeObservation(address, name, SniMode(mode), started_at, roots, leaf)


class SniMode(StrEnum):
    """Whether the probe sends its verification name as TLS SNI."""

    SEND = "send"
    OMIT = "omit"


@dataclass(frozen=True, slots=True)
class HandshakeObservation:
    """Owned evidence from one fresh, verified TLS handshake."""

    endpoint: str
    verified_name: str
    sni: SniMode
    #: Connection start time in Unix nanoseconds.
    started_at_ns: int
    #: 32-byte fingerprint of the trusted CA root set.
    trust_roots_sha256: bytes
    #: DER encoding of the certificate returned by the peer.
    leaf_der: bytes


def probe_handshake(
    endpoint: str,
    *,
    verification_name: str,
    sni: SniMode,
    ca_pem: bytes,
    timeout: timedelta,
) -> HandshakeObservation:
    """Open one connection to a literal IPv4 or bracketed IPv6 address and port.

    Both SNI modes verify the DNS name against the explicit PEM trust roots.
    The timeout is rounded down to whole milliseconds and must be at least one
    millisecond. The native probe sends no application data and raises a
    typed SDK error when verification or the handshake fails.

    Attribute the physical serving member independently when the endpoint
    is shared across devices.
    """
    return _observation(_native.probe_tls_handshake(
        endpoint, verification_name, sni, ca_pem, timeout // timedelta(milliseconds=1)
    ))


@dataclass(frozen=True, slots=True)
class SocketEndpoint:
    """An actual socket address and its IPv6 interface scope."""

    ip: IPv4Address | IPv6Address
    port: int
    scope_id: int


@dataclass(frozen=True, slots=True)
class TLSConnection:
    """Borrow a verified socket during the synchronous inspection callback.

    The handshake and addresses remain useful after return. Socket methods
    require the active inspection on its original thread.
    """

    handshake: HandshakeObservation
    local: SocketEndpoint
    peer: SocketEndpoint
    _handle: _native.TLSInspection = field(repr=False, compare=False)

    def remaining(self) -> timedelta:
        """Return the positive remaining budget, rounded down to milliseconds."""
        return timedelta(milliseconds=self._handle.remaining_ms())

    def read(self, limit: int) -> bytes:
        """Read up to limit bytes once. Empty bytes indicate end of stream.

        Limit must be between 1 and 65536.
        """
        return self._handle.read(limit)

    def write(self, data: bytes) -> int:
        """Write 1 to 65536 bytes once and return the accepted byte count.

        A short count leaves the remainder with the caller. A write failure
        can occur after some data has reached the peer.
        """
        return self._handle.write(data)

    def flush(self) -> None:
        """Flush buffered TLS output within the original deadline."""
        self._handle.flush()


def inspect_handshake(
    endpoint: str,
    callback: Callable[[TLSConnection], _T],
    *,
    verification_name: str,
    sni: SniMode,
    ca_pem: bytes,
    timeout: timedelta,
) -> tuple[HandshakeObservation, _T]:
    """Inspect an open native TLS connection after the peer is verified.

    The callback can correlate the actual socket addresses with a BIG-IP
    connection row and can exchange reviewed application data. The timeout
    covers both handshake and inspection. Use :meth:`TLSConnection.remaining`
    to bound external work.

    The SDK closes the socket on return and re-raises callback exceptions.
    A trust failure skips the callback. A successful callback that returns
    after the deadline yields no handshake observation.
    """
    observation, result = _native.inspect_tls_handshake(
        endpoint, verification_name, sni, ca_pem,
        timeout // timedelta(milliseconds=1), _inspection_callback(callback),
    )
    return _observation(observation), result


def _inspection_callback(callback: Callable[[TLSConnection], _T]) -> Callable[..., _T]:
    if not callable(callback) or is_async(callback):
        raise TypeError("a synchronous TLS inspection callback is required")

    def inspect_connection(
        handle: _native.TLSInspection,
        evidence: _ObservationRecord,
        local: tuple[str, int, int],
        peer: tuple[str, int, int],
    ) -> _T:
        result = callback(TLSConnection(
            _observation(evidence),
            SocketEndpoint(ip_address(local[0]), local[1], local[2]),
            SocketEndpoint(ip_address(peer[0]), peer[1], peer[2]),
            handle,
        ))
        if inspect.isawaitable(result):
            if inspect.iscoroutine(result):
                result.close()
            raise TypeError("the TLS inspection callback must return synchronously")
        return result

    return inspect_connection
