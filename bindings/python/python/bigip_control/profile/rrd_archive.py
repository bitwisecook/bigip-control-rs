# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Original RRD files from an explicitly qualified host snapshot provider."""

from collections.abc import Awaitable
from dataclasses import dataclass, field
from enum import StrEnum
from typing import Protocol

from bigip_control.driver.rest import RRDDataset
from bigip_control.profile import DeviceIdentity


class RRDConsistency(StrEnum):
    """How the provider preserved a consistent view of the appliance file."""

    IMMUTABLE_SNAPSHOT = "immutable-snapshot"
    COORDINATED_READ = "coordinated-read"
    UNVERIFIED = "unverified"


@dataclass(frozen=True)
class RRDArchiveOrigin:
    """The authenticated appliance authority, physical member, build and boot."""

    authority: str
    device: DeviceIdentity
    boot_id: str


@dataclass(frozen=True)
class RRDArchiveRequest:
    """A fixed device dataset and a positive byte ceiling."""

    dataset: RRDDataset
    max_bytes: int


@dataclass(frozen=True)
class RRDArchiveReceipt:
    """Evidence for the original bytes that the provider read."""

    origin: RRDArchiveOrigin
    dataset: RRDDataset
    consistency: RRDConsistency
    length: int
    sha256: str


@dataclass(frozen=True)
class RRDArchive:
    """Verified receipt and owned, immutable bytes in the original RRD layout."""

    receipt: RRDArchiveReceipt
    data: bytes = field(repr=False)


class RRDArchiveStream(Protocol):
    """One opened snapshot, closed by the SDK even when the transfer fails."""

    def read(self, max_bytes: int) -> bytes | Awaitable[bytes]:
        """Return at most max_bytes. Empty bytes mean EOF."""
        ...

    def receipt(self) -> RRDArchiveReceipt | Awaitable[RRDArchiveReceipt]:
        """Return the observed metadata and digest after EOF."""
        ...

    def close(self) -> None | Awaitable[None]:
        """Release the opened snapshot and any coordination it owns."""
        ...


class RRDArchiveProvider(Protocol):
    """A trusted provider qualified for its authenticated transport and build."""

    def origin(self) -> RRDArchiveOrigin | Awaitable[RRDArchiveOrigin]:
        """Observe the physical source on the provider's pinned connection."""
        ...

    def open(
        self, expected: RRDArchiveOrigin, request: RRDArchiveRequest,
    ) -> RRDArchiveStream | Awaitable[RRDArchiveStream]:
        """Open an authorised, coordinated or immutable snapshot of the fixed dataset."""
        ...
