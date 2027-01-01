# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""ConfigSync of a device group: what each peer reports, and a reviewed push from one of them."""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass
from types import MappingProxyType
from typing import Any, Literal, Self


@dataclass(frozen=True, slots=True)
class ConfigSyncRevision:
    """The identifier of one commit in a device group."""

    #: The full name of the device that made the change.
    originator: str
    id: int
    device_data_id: int
    #: The native time stamp. It has no meaning outside the device group.
    timestamp: int

    def _wire(self) -> dict[str, Any]:
        return {name: getattr(self, name) for name in self.__slots__}


@dataclass(frozen=True, slots=True)
class ConfigSyncGroup:
    """A device group, as one of its devices sees it."""

    group: str
    #: The full name of the device that gave the answer.
    local: str
    auto_sync: bool | None
    full_load_on_sync: bool | None
    kind: Literal["sync-only", "sync-failover"] | None
    #: The commit of each device by its full name. ``None`` is not known.
    members: Mapping[str, ConfigSyncRevision | None]

    @classmethod
    def _read(cls, report: dict[str, Any]) -> Self:
        members = {
            name: None if revision is None else ConfigSyncRevision(**revision)
            for name, revision in report["members"].items()
        }
        return cls(**{**report, "members": MappingProxyType(members)})


@dataclass(frozen=True, slots=True)
class ConfigSyncTarget:
    """A device group with all its peers, and the commit that each of them must have."""

    group: str
    #: The full name of the device behind each authority.
    peers: Mapping[str, str]
    expected: ConfigSyncRevision

    @classmethod
    def _read(cls, report: dict[str, Any]) -> Self:
        return cls(report["group"], MappingProxyType(report["peers"]), ConfigSyncRevision(**report["expected"]))

    def _wire(self) -> dict[str, Any]:
        return {"group": self.group, "peers": dict(self.peers), "expected": self.expected._wire()}


@dataclass(frozen=True, slots=True)
class ConfigSyncIntent:
    """A push of the commit of one device to its whole group."""

    #: The authority of the device that has the new commit.
    writer: str
    #: The commit that all the peers had before the change.
    previous: ConfigSyncRevision
    target: ConfigSyncTarget

    @classmethod
    def _read(cls, report: dict[str, Any]) -> Self:
        return cls(
            report["writer"], ConfigSyncRevision(**report["previous"]), ConfigSyncTarget._read(report["target"])
        )

    def _wire(self) -> dict[str, Any]:
        return {"writer": self.writer, "previous": self.previous._wire(), "target": self.target._wire()}


@dataclass(frozen=True, slots=True)
class ConfigSyncEvidence:
    """What each peer reports."""

    expected: ConfigSyncRevision
    #: The answer of each authority.
    peers: Mapping[str, ConfigSyncGroup]
    #: Whether each peer has the expected commit.
    converged: bool

    @classmethod
    def _read(cls, report: dict[str, Any]) -> Self:
        peers = {authority: ConfigSyncGroup._read(group) for authority, group in report["peers"].items()}
        return cls(ConfigSyncRevision(**report["expected"]), MappingProxyType(peers), report["converged"])


@dataclass(frozen=True, slots=True)
class ConfigSyncPreview:
    """Whether a push can start, and why not."""

    intent: ConfigSyncIntent
    evidence: ConfigSyncEvidence
    #: The reason for each authority that stops the push.
    blocked: Mapping[str, Literal["membership", "group-policy", "revision"]]
    #: A peer that receives the configuration can also save it.
    receiving_peers_can_save: bool
    ready: bool

    @classmethod
    def _read(cls, report: dict[str, Any]) -> Self:
        return cls(
            ConfigSyncIntent._read(report["intent"]),
            ConfigSyncEvidence._read(report["evidence"]),
            MappingProxyType(report["blocked"]),
            report["receiving_peers_can_save"],
            report["ready"],
        )


@dataclass(frozen=True, slots=True)
class ConfigSyncRecord:
    """One push in the journal."""

    id: str
    intent: ConfigSyncIntent
    #: ``attempted`` and ``acknowledged`` have no result yet.
    state: Literal["attempted", "acknowledged", "not-sent", "satisfied"]
    #: Whether the device took the command. It does not tell that the peers have the commit.
    acknowledged: bool
    evidence: ConfigSyncEvidence | None

    @classmethod
    def _read(cls, report: dict[str, Any]) -> Self:
        evidence = report["evidence"]
        return cls(
            report["id"],
            ConfigSyncIntent._read(report["intent"]),
            report["state"],
            report["acknowledged"],
            None if evidence is None else ConfigSyncEvidence._read(evidence),
        )


@dataclass(frozen=True, slots=True)
class ConfigSyncReservation:
    """A device group that a stage of an estate keeps for itself."""

    #: The group, with the commit that its peers had before the stage.
    before: ConfigSyncTarget
    traffic_group: str | None
    #: The commit of the stage.
    expected: ConfigSyncRevision | None
    evidence: ConfigSyncEvidence | None
    #: The authority that had the traffic at the last check.
    serving: str | None

    @classmethod
    def _read(cls, report: dict[str, Any]) -> Self:
        expected, evidence = report["expected"], report["evidence"]
        return cls(
            ConfigSyncTarget._read(report["before"]),
            report.get("traffic_group"),
            None if expected is None else ConfigSyncRevision(**expected),
            None if evidence is None else ConfigSyncEvidence._read(evidence),
            report.get("serving"),
        )
