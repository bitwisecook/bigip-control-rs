# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read-only relationships between workloads and estate objects."""

from __future__ import annotations

from collections.abc import Awaitable, Callable, Sequence
from dataclasses import dataclass
from typing import Any

from bigip_control.adaptor import Key


@dataclass(frozen=True, slots=True)
class WorkloadId:
    """A workload in its provider's namespace."""

    provider: str
    name: str


@dataclass(frozen=True, slots=True)
class AssociationObject:
    """An estate object or part, qualified by its authority."""

    authority: str
    key: Key[Any]


AssociationLookup = WorkloadId | AssociationObject


@dataclass(frozen=True, slots=True)
class WorkloadAssociation:
    """A relationship from one source. An ambiguity marks a candidate."""

    workload: WorkloadId
    object: AssociationObject
    ambiguity: str | None = None


@dataclass(frozen=True, slots=True)
class AssociationSource:
    """One source and its evidence. A partial source with no rows may lack a revision."""

    source: str
    revision: str | None
    associations: tuple[WorkloadAssociation, ...] = ()
    partial_reason: str | None = None


@dataclass(frozen=True, slots=True)
class AssociationReport:
    """The original lookup and its source observations. It grants no write authority."""

    lookup: AssociationLookup
    sources: tuple[AssociationSource, ...]


AssociationResolver = Callable[[AssociationLookup], Sequence[AssociationSource]]
AsyncAssociationResolver = Callable[[AssociationLookup], Awaitable[Sequence[AssociationSource]]]
