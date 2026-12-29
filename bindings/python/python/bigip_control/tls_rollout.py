# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Verify configured and independently served certificate evidence."""

from collections.abc import Sequence
from dataclasses import dataclass
from enum import StrEnum

from bigip_control import _native

__all__ = [
    "ConfiguredInventory",
    "ConfiguredSelection",
    "HandshakeProof",
    "LeafIdentity",
    "RequiredSelection",
    "Rollout",
    "RolloutVerification",
    "ScopeHold",
    "SelectionStatus",
    "SelectionVerification",
    "Selector",
    "ServingPath",
    "verify_rollout",
]


class Selector(StrEnum):
    """How the listener selects a certificate."""

    SNI = "sni"
    DEFAULT_PROFILE = "default-profile"
    IRULE = "irule"
    LTM_POLICY = "ltm-policy"


@dataclass(frozen=True, slots=True)
class ServingPath:
    """A certificate selection on an identified physical member.

    The listener and any dynamic selector object use qualified BIG-IP paths.
    Use None as the server name for a connection without SNI.
    """

    member: str
    listener: str
    selector: Selector
    selector_object: str | None = None
    server_name: str | None = None


@dataclass(frozen=True, slots=True)
class LeafIdentity:
    """A normalised hexadecimal serial and the leaf SHA-256 digest."""

    serial: str
    sha256: str


@dataclass(frozen=True, slots=True)
class RequiredSelection:
    """Reviewed selector inputs and the trust policy for one path.

    Supply a verification name even for a connection without SNI.
    Digests and revisions are SHA-256 hexadecimal strings.
    """

    path: ServingPath
    selector_digest: str
    verification_name: str
    trust_revision: str


@dataclass(frozen=True, slots=True)
class Rollout:
    """The approved generation and required paths, with times in whole Unix seconds."""

    generation: str
    scope_revision: str
    expected_leaf: LeafIdentity
    evidence_not_before: int
    leaf_expires_at: int
    max_evidence_age: int
    required: tuple[RequiredSelection, ...]


@dataclass(frozen=True, slots=True)
class ConfiguredSelection:
    """Independent configuration readback for one path.

    Use None if the source cannot supply the selector digest or leaf.
    """

    path: ServingPath
    observed_at: int
    selector_digest: str | None = None
    leaf: LeafIdentity | None = None


@dataclass(frozen=True, slots=True)
class ConfiguredInventory:
    """Configuration coverage and readback for the scoped selector inventory."""

    scope_revision: str
    complete: bool
    selections: tuple[ConfiguredSelection, ...]


@dataclass(frozen=True, slots=True)
class HandshakeProof:
    """Independent observation of a TLS connection.

    Attach the attributed physical member, observed selector digest and
    verified name and trust scope when available. Use None for unproved
    evidence. The observation time is in whole Unix seconds.
    """

    generation: str
    scope_revision: str
    path: ServingPath
    observed_at: int
    fresh_handshake: bool
    chain_verified: bool
    leaf: LeafIdentity | None = None
    selector_digest: str | None = None
    serving_member: str | None = None
    trust_revision: str | None = None
    verified_name: str | None = None


class ScopeHold(StrEnum):
    """Why completion is held at fleet scope."""

    UNKNOWN = "unknown"
    EMPTY_SCOPE = "empty-scope"
    INVALID_SCOPE = "invalid-scope"
    OUTSIDE_VALIDITY = "outside-validity"
    INCOMPLETE_INVENTORY = "incomplete-inventory"
    SCOPE_REVISION_CHANGED = "scope-revision-changed"
    UNEXPECTED_SELECTION = "unexpected-selection"


class SelectionStatus(StrEnum):
    """The result for one approved path."""

    UNKNOWN = "unknown"
    ABSENT_CONFIGURATION = "absent-configuration"
    AMBIGUOUS_CONFIGURATION = "ambiguous-configuration"
    STALE_CONFIGURATION = "stale-configuration"
    UNVERIFIED_SELECTOR = "unverified-selector"
    CHANGED_SELECTOR = "changed-selector"
    UNKNOWN_CONFIGURED_LEAF = "unknown-configured-leaf"
    WRONG_CONFIGURED_LEAF = "wrong-configured-leaf"
    MISSING_HANDSHAKE = "missing-handshake"
    UNBOUND_HANDSHAKE = "unbound-handshake"
    STALE_HANDSHAKE = "stale-handshake"
    AMBIGUOUS_HANDSHAKE = "ambiguous-handshake"
    HANDSHAKE_NOT_FRESH = "handshake-not-fresh"
    UNVERIFIED_MEMBER = "unverified-member"
    UNVERIFIED_TRUST = "unverified-trust"
    UNKNOWN_SERVED_LEAF = "unknown-served-leaf"
    WRONG_SERVED_LEAF = "wrong-served-leaf"
    VERIFIED = "verified"


@dataclass(frozen=True, slots=True)
class SelectionVerification:
    """The owned path and verification result."""

    path: ServingPath
    status: SelectionStatus


@dataclass(frozen=True, slots=True)
class RolloutVerification:
    """An owned result, with selection outcomes in approved order."""

    generation: str
    reviewed_scope_revision: str
    observed_scope_revision: str
    evaluated_at: int
    complete: bool
    scope_holds: tuple[ScopeHold, ...]
    selections: tuple[SelectionVerification, ...]


def verify_rollout(
    request: Rollout,
    inventory: ConfiguredInventory,
    proofs: Sequence[HandshakeProof],
    now: int,
) -> RolloutVerification:
    """Verify typed configuration and handshake evidence without I/O.

    Use whole Unix seconds for now. A held rollout returns a normal report
    with complete false. A malformed digest, object path or selector raises
    :class:`~bigip_control.errors.InvalidError`.
    """
    generation, reviewed, observed, evaluated_at, complete, holds, rows = (
        _native.verify_tls_rollout(request, inventory, proofs, now)
    )
    selections = tuple(
        SelectionVerification(
            ServingPath(member, listener, Selector(selector), selector_object, server_name),
            SelectionStatus(status),
        )
        for (member, listener, selector, selector_object, server_name), status in rows
    )
    return RolloutVerification(
        generation, reviewed, observed, evaluated_at, complete,
        tuple(ScopeHold(hold) for hold in holds), selections,
    )
