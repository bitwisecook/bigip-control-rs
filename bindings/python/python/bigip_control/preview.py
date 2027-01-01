# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""What a preview and a commit tell about each change. ``Preview`` and ``CommitOutcome`` give these classes."""

from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING, Any, Literal

if TYPE_CHECKING:
    from bigip_control import FieldState, FieldValue, Key


@dataclass(frozen=True, slots=True)
class PreviewChange:
    """One change of a field, or of a whole object."""

    key: Key[Any]
    #: The path of the field. Empty for an object that the change adds or deletes.
    path: tuple[str, ...]
    #: ``pending`` waits for a value that another resource gives.
    classification: Literal["managed_change", "pending", "no_change"]
    before: FieldState
    operation: Literal["set", "clear", "add", "delete", "secret"]
    #: The new value. ``None`` for a null, a secret, a pending value, and an operation without a value.
    value: FieldValue | None
    #: Where a pending value comes from.
    pending: str | None
    #: The revision of the object that the change was compared with.
    revision: int | None


@dataclass(frozen=True, slots=True)
class PreviewUnit:
    """One group of writes that goes into effect together."""

    #: The object that the device stores.
    footprint: str
    #: Each write, which can be wider than the change.
    writes: tuple[str, ...]
    guarantee: str
    route: str
    #: The native form, only to show it to a person.
    native: str


@dataclass(frozen=True, slots=True)
class PreviewGroup:
    """One ordered group of a plan. It commits before the next group."""

    driver: str
    keys: tuple[Key[Any], ...]


@dataclass(frozen=True, slots=True)
class PreviewNotice:
    """Something that a person must know before the commit. ``str`` gives the reason."""

    code: str
    #: The object, as text.
    target: str | None
    reason: str

    def __str__(self) -> str:
        return self.reason


@dataclass(frozen=True, slots=True)
class AuditedField:
    """One field before the change, after the change, and in the readback. The values are texts."""

    path: str
    baseline: str
    after: str
    current: str
    standing: Literal["after", "baseline", "other", "another-form", "not-proven"]


@dataclass(frozen=True, slots=True)
class CommitAudit:
    """The readback of a commit, with its verdict."""

    key: Key[Any]
    attempt: str
    verdict: Literal[
        "committed",
        "incomplete",
        "drifted",
        "integrity",
        "not-committed",
        "satisfied",
        "readback-only",
        "in-doubt",
    ]
    #: The driver of the read.
    source: str
    revision: int | None
    #: The revision of the fence, where the route has one.
    fence_generation: int | None
    fields: tuple[AuditedField, ...]


# The native module calls these functions.


def _change(
    key: Key[Any], path: list[str], classification: Any, before: FieldState, edit: dict[str, Any], revision: int | None
) -> PreviewChange:
    return PreviewChange(
        key, tuple(path), classification, before, edit["op"], edit.get("value"), edit.get("pending"), revision
    )


def _group(driver: str, keys: list[Key[Any]]) -> PreviewGroup:
    return PreviewGroup(driver, tuple(keys))


def _unit(footprint: str, writes: list[str], guarantee: str, route: str, native: str) -> PreviewUnit:
    return PreviewUnit(footprint, tuple(writes), guarantee, route, native)


def _audit(key: Key[Any], report: dict[str, Any]) -> CommitAudit:
    fields = tuple(AuditedField(**field) for field in report.pop("fields"))
    return CommitAudit(**{**report, "key": key, "fields": fields})
