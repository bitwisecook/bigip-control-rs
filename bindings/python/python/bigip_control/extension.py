# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The parts that a program can add to the library, and the data that they use.

An ``Allocator`` is the authority for addresses, such as an IPAM. ``Providers.allocator`` adds
it, and ``Adaptor.allocations`` gives its reservations in the journal. A ``NamingPolicy`` gives
the names of new objects to ``names_for_placement``.

All the data is plain dictionaries, thus a program can save it as JSON. A value that the program
returns can also have ``ipaddress`` objects and sets. Times are seconds since 1970.
"""

from __future__ import annotations

import ipaddress
import json
from collections.abc import Mapping, Sequence
from typing import Any, Literal, NotRequired, Protocol, TypedDict

from bigip_control.errors import BigipError, _Record

_ADDRESSES = (
    ipaddress.IPv4Address,
    ipaddress.IPv6Address,
    ipaddress.IPv4Network,
    ipaddress.IPv6Network,
)

Family = Literal["v4", "v6"]
Delivery = Literal["not-sent", "maybe-delivered", "answered"]


class ExtensionError(BigipError):
    """A refusal of the program, with a code of its own such as ``acme.ipam.closed``.

    ``delivery`` tells the library if the external system got the request. After ``not-sent`` the
    same request can start again. After each other value, and after each other exception, the
    library inspects the operation. The message must not contain a secret.
    """

    def __init__(
        self,
        code: str,
        message: str,
        *,
        class_: str = "invalid",
        delivery: Delivery = "maybe-delivered",
    ) -> None:
        super().__init__(
            _Record(
                code=code, class_=class_, message=message, retry="never", delivery=delivery, retryable=False
            )
        )


class Query(TypedDict):
    """What a planner asks an allocator for. It changes nothing."""

    scope: str
    purpose: str
    family: Family
    labels: NotRequired[dict[str, str]]
    limit: int


class Candidate(TypedDict):
    """A pool or an address, or the code and the message of its exclusion."""

    pool: str
    address: NotRequired[str | None]
    free: int
    excluded: NotRequired[tuple[str, str] | None]


class Candidates(TypedDict):
    """The candidates at one revision, the best first."""

    revision: str
    observed_at: int
    complete: bool
    candidates: list[Candidate]


class Proposal(TypedDict):
    """The allocation that a plan needs. ``id`` is stable across the tries of one request."""

    id: str
    scope: str
    pool: str
    purpose: str
    family: Family
    address: NotRequired[str | None]
    units: int
    until: NotRequired[int | None]


class Allocation(TypedDict):
    """What an allocator says of one operation. Each change makes ``epoch`` higher."""

    operation: str
    status: Literal["tentative", "committed", "released", "expired", "refused", "unknown"]
    epoch: int
    scope: str
    pool: str
    address: NotRequired[str | None]
    units: int
    until: NotRequired[int | None]
    record: NotRequired[str]
    reason: NotRequired[str]


class Object(TypedDict):
    """An object of a device that uses an allocation. ``name`` is the full path."""

    authority: str
    kind: str
    name: str


class Binding(TypedDict):
    """The objects that use an allocation, and until when a rollback can need it."""

    objects: list[Object]
    keep_until: NotRequired[int | None]


class Proof(TypedDict):
    """The evidence for a release: each drained object, and each object without the address."""

    drained: dict[str, int]
    unused: list[Object]
    observed_at: int


class Identity(TypedDict):
    """The allocator that made a reservation."""

    name: str
    version: str


class Reservation(TypedDict):
    """One reservation, as the journal keeps it."""

    id: str
    provider: Identity
    proposal: Proposal
    revision: str
    state: Literal["requested", "not-sent", "held", "changed", "refused", "expired", "released"]
    allocation: Allocation | None
    observed: NotRequired[Allocation]
    pending: NotRequired[dict[str, Any]]
    binding: NotRequired[Binding]
    drained: NotRequired[dict[str, int]]


class Allocator(Protocol):
    """An allocator of the program. Each method is sync, and has its own time limit.

    Each change has the ID of the operation that reserved, and the epoch that the library
    expects in ``held``. Refuse a change if the epoch is different.

    ``repeats`` is optional. It is true if a second ``reserve`` with one operation cannot make a
    second reservation. ``accepts(version)`` is optional. It says if this version can use the
    records of another version.
    """

    name: str
    version: str

    def candidates(self, query: Query, /) -> Candidates: ...
    def reserve(self, proposal: Proposal, revision: str, operation: str, /) -> Allocation: ...
    def inspect(self, operation: str, /) -> Allocation:
        """Give ``unknown`` if there is no record, because a request can arrive late."""
        ...

    def renew(self, held: Allocation, until: int, /) -> Allocation: ...
    def commit(self, held: Allocation, binding: Binding, /) -> Allocation: ...
    def release(self, held: Allocation, proof: Proof, /) -> Allocation: ...


class NameRequest(TypedDict):
    """What a policy knows when it gives a name."""

    id: str
    component: str
    kind: str
    application: str
    owner: str
    role: str
    authority: str
    folder: NotRequired[str]
    dimensions: dict[str, str]
    labels: dict[str, str]
    facts: dict[str, str]


class ProposedName(TypedDict):
    """The full path, the identifier of the rule, and the reason for a review."""

    path: str
    rule: str
    explanation: NotRequired[str]


class PolicySource(TypedDict):
    version: str
    rule: str
    explanation: str


class NameBinding(TypedDict):
    """The name of one component on one authority. Keep the list with the release."""

    id: str
    authority: str
    kind: str
    path: str
    source: Literal["explicit", "adopted"] | dict[Literal["policy"], PolicySource]


class NamingPolicy(Protocol):
    """The names of an organisation. ``version`` identifies the rules."""

    version: str

    def render(self, request: NameRequest, /) -> ProposedName | None:
        """The name of a new object, or ``None`` if no rule applies."""
        ...


#: The authority of each unit, by role and then by unit.
Authorities = Mapping[str, Mapping[str, str]]
#: The facts for the names, by component.
Facts = Mapping[str, Mapping[str, str]]


def adopted(id: str, authority: str, kind: str, path: str) -> NameBinding:
    """Binds a component to an object that is there already. The object keeps its name.

    This does not give ownership of the object. ``Device.adopt`` does that.
    """
    return {"id": id, "authority": authority, "kind": kind, "path": path, "source": "adopted"}


def _plain(value: object) -> object:
    if isinstance(value, _ADDRESSES):
        return str(value)
    if isinstance(value, set | frozenset):
        return sorted(value, key=str)
    if isinstance(value, Mapping):
        return dict(value)
    if isinstance(value, Sequence):
        return list(value)
    raise TypeError(f"a value of the type {type(value).__name__} is not plain data")


def _dumps(value: object) -> str:
    return json.dumps(value, default=_plain)


__all__ = [
    "Allocation",
    "Allocator",
    "Authorities",
    "Binding",
    "Candidate",
    "Candidates",
    "Delivery",
    "ExtensionError",
    "Facts",
    "Family",
    "Identity",
    "NameBinding",
    "NameRequest",
    "NamingPolicy",
    "Object",
    "PolicySource",
    "Proof",
    "Proposal",
    "ProposedName",
    "Query",
    "Reservation",
    "adopted",
]
