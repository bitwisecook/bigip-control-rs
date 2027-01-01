# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Collect exact-protocol application HTTP evidence from a native vantage."""

from __future__ import annotations

from dataclasses import dataclass, field
from datetime import timedelta
from enum import StrEnum

from bigip_control import _native

__all__ = ["Evidence", "Method", "Plain", "Protocol", "Request", "TLS", "Verified", "observe"]


class Protocol(StrEnum):
    """The exact HTTP version on the wire."""

    HTTP10 = "HTTP/1.0"
    HTTP11 = "HTTP/1.1"
    HTTP2 = "HTTP/2"
    HTTP3 = "HTTP/3"


class Method(StrEnum):
    """The permitted request methods."""

    HEAD = "HEAD"
    GET = "GET"


@dataclass(frozen=True, slots=True)
class Plain:
    """Explicit cleartext HTTP."""


@dataclass(frozen=True, slots=True)
class TLS:
    """Verify the certificate for the request authority."""

    #: Exclusive PEM roots, or empty to use the public Web PKI bundle.
    ca_pem: bytes = field(default=b"", repr=False)
    #: Optional exact SHA-256 digest of the DER leaf.
    leaf_sha256: bytes | None = None


@dataclass(frozen=True, slots=True, kw_only=True)
class Request:
    """One HTTP request to an operator-approved literal socket address."""

    endpoint: str
    authority: str
    vantage: str
    scope_revision: str
    resource: str = "/"
    http_host: str | None = None
    protocol: Protocol = Protocol.HTTP11
    method: Method = Method.HEAD
    trust: Plain | TLS = TLS()
    timeout: timedelta = timedelta(seconds=5)


@dataclass(frozen=True, slots=True)
class Verified:
    """TLS trust verified on the socket that served the response."""

    name: str
    leaf_sha256: bytes
    roots_sha256: bytes | None


@dataclass(frozen=True, slots=True)
class Evidence:
    """Owned serving evidence, including statuses such as HTTP 302 or 503."""

    vantage: str
    scope_revision: str
    endpoint: str
    authority: str
    resource: str
    http_host: str | None
    requested_protocol: Protocol
    observed_protocol: Protocol
    method: Method
    peer: str
    local: str | None
    trust: Plain | Verified
    status: int
    headers: tuple[tuple[str, str], ...]
    #: UTC start time in Unix nanoseconds.
    started_at_ns: int
    #: Monotonic nanoseconds through receipt of complete response headers.
    headers_elapsed_ns: int


def observe(request: Request) -> Evidence:
    """Run a bounded HEAD or GET while releasing the Python interpreter lock.

    The native transport verifies the pinned peer and the requested version,
    returns allowable headers and closes the socket. It does not follow
    redirects, retry, or fall back to another protocol. Failures raise the
    corresponding typed SDK exception. The time limit is rounded down to
    whole milliseconds and must be positive.
    """
    match request.trust:
        case TLS(ca_pem=ca_pem, leaf_sha256=pin):
            trust_fields = (True, ca_pem, pin)
        case Plain():
            trust_fields = (False, b"", None)
        case _:
            raise TypeError("HTTP probe trust must be Plain or TLS")
    record = _native.observe_http(
        (
            request.endpoint, request.vantage, request.scope_revision, request.authority,
            request.resource, request.http_host, request.protocol, request.method,
        ),
        trust_fields,
        request.timeout // timedelta(milliseconds=1),
    )
    return Evidence(
        request.vantage, request.scope_revision, request.endpoint, request.authority, request.resource,
        request.http_host, Protocol(request.protocol), Protocol(record.observed_protocol),
        Method(request.method), record.peer, record.local,
        Plain() if record.trust is None else Verified(*record.trust),
        record.status, tuple(record.headers), record.started_at_ns, record.headers_elapsed_ns,
    )
