# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Configured certificate file metadata derived from a loaded view."""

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
