# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Collect verified TLS evidence from a serving listener."""

from dataclasses import dataclass
from datetime import timedelta
from enum import StrEnum

from bigip_control import _native

__all__ = ["HandshakeObservation", "SniMode", "probe_handshake"]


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
    address, name, mode, started_at, roots, leaf = _native.probe_tls_handshake(
        endpoint, verification_name, sni, ca_pem, timeout // timedelta(milliseconds=1)
    )
    return HandshakeObservation(address, name, SniMode(mode), started_at, roots, leaf)
