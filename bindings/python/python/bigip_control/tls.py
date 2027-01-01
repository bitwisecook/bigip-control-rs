# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Configured certificates and SSL profile findings from a loaded view."""

from dataclasses import dataclass
from enum import StrEnum

from bigip_control import Key, View

__all__ = [
    "CertificateExpiryInventory",
    "CertificateFileExpiry",
    "ExpiryState",
    "ExpiryUnavailable",
    "InventoryRefusal",
    "UnreadReason",
    "certificate_expiry_inventory",
    "Certificate",
    "CertificateFindings",
    "CertificatePublicKey",
    "CipherGroup",
    "CipherSuites",
    "SslProfile",
    "SslSide",
    "UnreadCertificate",
    "certificate_findings",
    "ssl_profile_findings",
]


class ExpiryState(StrEnum):
    """Why a file has no usable expiry."""
    PRESENCE_UNKNOWN = "presence-unknown"
    UNREAD = "unread"
    MISSING = "missing"
    INVALID = "invalid"
    OUT_OF_RANGE = "out-of-range"
    UNAVAILABLE = "unavailable"


class UnreadReason(StrEnum):
    """Why a source could not read a field or determine presence."""
    NOT_REQUESTED = "not-requested"
    NOT_VISIBLE = "not-visible"
    TRUNCATED = "truncated"
    UNSUPPORTED = "unsupported"
    FAILED = "failed"


@dataclass(frozen=True, slots=True)
class ExpiryUnavailable:
    """An unavailable expiry and its source reason when supplied."""
    state: ExpiryState
    unread_reason: UnreadReason | None
    detail: str | None


@dataclass(frozen=True, slots=True)
class CertificateFileExpiry:
    """The expiry recorded for one configured certificate file.

    expires_unix_ns counts nanoseconds since the Unix epoch without
    floating-point loss. unavailable describes why expiry is absent.
    """
    key: Key
    expires_unix_ns: int | None
    unavailable: ExpiryUnavailable | None


@dataclass(frozen=True, slots=True)
class InventoryRefusal:
    """The source diagnostic for a refused certificate file read."""
    class_name: str
    code: str
    message: str


@dataclass(frozen=True, slots=True)
class CertificateExpiryInventory:
    """Configured files and the scope and time of the view.

    complete covers the kind across all partitions without a refusal.
    read_at_unix_ns is the oldest answer time when one was recorded.
    Proven absences are omitted from files.
    """
    authority: str
    read_at_unix_ns: int | None
    complete: bool
    refusal: InventoryRefusal | None
    files: tuple[CertificateFileExpiry, ...]


def certificate_expiry_inventory(view: View) -> CertificateExpiryInventory:
    """Project configured certificate file expiry without device I/O.

    Use a view that loaded sys/file/ssl-cert. An empty complete inventory
    means the source found no files in that scope. Each row describes the
    configured file, including the file-level expiry for a certificate bundle.
    """
    authority, read_at, complete, refusal, files = view._certificate_expiry()
    rows = []
    for key, expiry, failure in files:
        unavailable = None
        if failure is not None:
            state, reason, detail = failure
            unavailable = ExpiryUnavailable(
                ExpiryState(state), UnreadReason(reason) if reason is not None else None, detail,
            )
        rows.append(CertificateFileExpiry(key, expiry, unavailable))
    return CertificateExpiryInventory(
        authority, read_at, complete, InventoryRefusal(*refusal) if refusal else None, tuple(rows),
    )


@dataclass(frozen=True, slots=True)
class CertificatePublicKey:
    """The algorithm, size and optional named curve reported for a certificate."""
    algorithm: str
    bits: int
    curve: str | None


@dataclass(frozen=True, slots=True)
class Certificate:
    """Readable certificate detail. Position is one-based within the file."""
    path: str
    position: int
    subject: str
    issuer: str
    expires_unix_ns: int
    key: CertificatePublicKey


@dataclass(frozen=True, slots=True)
class UnreadCertificate:
    """A present file without readable per-certificate facts."""
    path: str
    reason: str


@dataclass(frozen=True, slots=True)
class CertificateFindings:
    """Owned certificate facts and unread files from the supplied view."""
    certificates: tuple[Certificate, ...]
    unread: tuple[UnreadCertificate, ...]


def certificate_findings(view: View) -> CertificateFindings:
    """Project certificate details without I/O.

    Use the source view for coverage. REST and archives can describe bundles.
    tmsh can give only the first certificate of a bundle.
    """
    certificates, unread = view._certificate_findings()
    return CertificateFindings(
        tuple(Certificate(path, position, subject, issuer, expires,
                          CertificatePublicKey(algorithm, bits, curve))
              for path, position, subject, issuer, expires, algorithm, bits, curve in certificates),
        tuple(UnreadCertificate(path, reason) for path, reason in unread),
    )


class SslSide(StrEnum):
    """The BIG-IP side of a configured SSL profile."""
    CLIENTSIDE = "client"
    SERVERSIDE = "server"


@dataclass(frozen=True, slots=True)
class CipherSuites:
    """An effective cipher suite string."""
    value: str


@dataclass(frozen=True, slots=True)
class CipherGroup:
    """The qualified path of an effective cipher group."""
    path: str


@dataclass(frozen=True, slots=True)
class SslProfile:
    """Effective settings the supplied view could resolve.

    A None post_quantum_groups means unknown. A known empty tuple means the
    profile cannot use a post-quantum group.
    """
    path: str
    side: SslSide
    ciphers: CipherSuites | CipherGroup | None
    post_quantum_groups: tuple[str, ...] | None


def ssl_profile_findings(view: View) -> tuple[SslProfile, ...]:
    """Resolve client and server SSL profiles without I/O.

    Include both profile kinds, their parents and any custom cipher group
    rules needed by the view.
    """
    results = []
    for path, side, cipher, groups in view._ssl_profile_findings():
        selection = None
        if cipher is not None:
            kind, value = cipher
            selection = CipherSuites(value) if kind == "suites" else CipherGroup(value)
        results.append(SslProfile(path, SslSide(side), selection, tuple(groups) if groups is not None else None))
    return tuple(results)
