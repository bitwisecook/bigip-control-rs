# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The errors of the library: one taxonomy, with one type for each class.

``BigipError`` is the base. Each type also extends the built-in type with the same meaning, so
a program that catches only ``LookupError`` or ``ConnectionError`` still handles it.
``retryable()`` is the one retry question. ``InDoubtError`` extends only ``BigipError``: an
effect was possibly applied, so the program keeps ``e.run.id`` and never sends again.
``PartialError`` is an ``ExceptionGroup``, so ``except*`` matches its items.

The fields are read-only properties over one private record. Exception classes have no
``__slots__``, because a class with slots cannot also extend ``OSError``.
"""

from __future__ import annotations

import errno
from collections.abc import Sequence
from dataclasses import dataclass, field
from typing import Any


@dataclass(frozen=True)
class RunRef:
    """The handle of a run. ``adaptor.run(ref.id)`` finds it from any process."""

    id: str


@dataclass(frozen=True)
class Native:
    """What the device said. For people and tests only."""

    status: int | None = None
    message_id: str | None = None
    text: str = ""


@dataclass(frozen=True)
class LastAttempt:
    """The class, the delivery and the code of the last try of an attempt in doubt."""

    class_: str
    delivery: str
    code: str


@dataclass(frozen=True)
class _Record:
    code: str
    class_: str
    message: str
    retry: str
    delivery: str
    retryable: bool
    operation: str | None = None
    target: str | None = None
    native: Native = field(default_factory=Native)
    run: RunRef | None = None
    attempt: str | None = None
    last_attempt: LastAttempt | None = None
    winner: str | None = None
    outcomes: tuple[tuple[str, BigipError | None], ...] = ()


class BigipError(Exception):
    """The base of every error of the library."""

    def __init__(self, record: _Record) -> None:
        super().__init__(record.message)
        self._record = record

    @property
    def code(self) -> str:
        """A stable code with a namespace, such as ``bigip.preview.changed``."""
        return self._record.code

    @property
    def class_(self) -> str:
        """The class of the taxonomy, such as ``stale``. ``unknown`` for a class that is new."""
        return self._record.class_

    @property
    def message(self) -> str:
        """One redacted line for a person. Its text can change between versions."""
        return self._record.message

    @property
    def retry(self) -> str:
        """The advice: ``never``, ``refresh``, ``after-delay``, ``inspect-attempt`` or
        ``operator-action``."""
        return self._record.retry

    @property
    def delivery(self) -> str:
        """``not-sent``, ``maybe-delivered`` or ``answered``, from the transport."""
        return self._record.delivery

    @property
    def operation(self) -> str | None:
        return self._record.operation

    @property
    def target(self) -> str | None:
        return self._record.target

    @property
    def native(self) -> Native:
        return self._record.native

    @property
    def run(self) -> RunRef | None:
        """The run, when a wait stopped after admission."""
        return self._record.run

    def retryable(self) -> bool:
        """True only when the class and the delivery permit a second try of the same request."""
        return self._record.retryable

    def __str__(self) -> str:
        return f"{self.class_}: {self.message} ({self.code})"


class InvalidError(BigipError, ValueError):
    """The request is not correct: a field, a value, a path, a plan."""


class UnsupportedError(BigipError):
    """The build, the driver, the carrier or the module cannot do this."""


class MissingInputError(BigipError, LookupError):
    """A secret, a file or a value is not available."""


class UnauthenticatedError(BigipError, PermissionError):
    """The device refused the credentials, also after one new login."""


class DeniedError(BigipError, PermissionError):
    """The role or the partition does not permit the operation."""


class NotFoundError(BigipError, LookupError):
    """The object, the file or the task does not exist."""


class NotLoadedError(BigipError, LookupError):
    """A property reached a link or a kind that the view did not load."""


class ConflictError(BigipError):
    """The object exists, a lock is held, or a fence exists."""


class LostRaceError(ConflictError):
    """An attempt of a different run committed the same fence."""

    @property
    def winner(self) -> str | None:
        """The attempt that won."""
        return self._record.winner


class StaleError(BigipError):
    """The baseline changed after the plan. Read again and plan again."""


class RefusedError(BigipError):
    """The device examined the change and refused it."""


class UnavailableError(BigipError, ConnectionError):
    """The device or a service did not answer, after the retries."""

    def __init__(self, record: _Record) -> None:
        super().__init__(record)
        self.errno = errno.ECONNREFUSED
        self.strerror = record.message


class ExhaustedError(BigipError):
    """A limit of the device or of the caller, after the retries."""


class DeadlineError(BigipError):
    """A deadline of the run passed before an effect was possibly delivered."""


class CancelledError(BigipError):
    """The caller cancelled. After admission only the wait stopped; ``run`` has the handle."""


class InDoubtError(BigipError):
    """An effect was possibly applied. Keep ``run.id``; ``run.outcome()`` later. Never send
    again."""

    @property
    def run(self) -> RunRef:
        """The run that holds the attempt."""
        assert self._record.run is not None
        return self._record.run

    @property
    def attempt(self) -> str:
        """An opaque reference to the attempt."""
        return self._record.attempt or ""

    @property
    def last_attempt(self) -> LastAttempt:
        """The class, the delivery and the cause of the last try. It never changes the type."""
        assert self._record.last_attempt is not None
        return self._record.last_attempt

    def retryable(self) -> bool:
        return False


class IntegrityError(BigipError):
    """A digest, a readback, an audit or an invariant does not agree. Stop and report."""


class InternalError(BigipError, RuntimeError):
    """A fault in the library."""


class PartialError(BigipError, ExceptionGroup[BigipError]):
    """Some items or participants failed and others succeeded. ``except*`` matches the items."""

    def __new__(cls, record: _Record, exceptions: list[BigipError] | None = None) -> PartialError:
        items = exceptions if exceptions is not None else [e for _, e in record.outcomes if e is not None]
        return super().__new__(cls, record.message, items or [InternalError(record)])

    def __init__(self, record: _Record, exceptions: list[BigipError] | None = None) -> None:
        self._record = record

    @property
    def outcomes(self) -> tuple[tuple[str, BigipError | None], ...]:
        """Each item or participant with ``None`` for a success, or its error."""
        return self._record.outcomes

    def derive(self, excs: Sequence[BigipError]) -> PartialError:  # type: ignore[override]
        return PartialError(self._record, list(excs))

    def retryable(self) -> bool:
        return False

    def __str__(self) -> str:
        return f"{self.class_}: {self.message} ({self.code})"


_TYPES: dict[str, type[BigipError]] = {
    "invalid": InvalidError,
    "unsupported": UnsupportedError,
    "missing-input": MissingInputError,
    "unauthenticated": UnauthenticatedError,
    "denied": DeniedError,
    "not-found": NotFoundError,
    "conflict": ConflictError,
    "stale": StaleError,
    "refused": RefusedError,
    "unavailable": UnavailableError,
    "exhausted": ExhaustedError,
    "deadline": DeadlineError,
    "cancelled": CancelledError,
    "integrity": IntegrityError,
    "internal": InternalError,
}


def _make(fields: dict[str, Any]) -> BigipError:
    """Makes the error of one record that the native module gives."""
    kind = fields.pop("kind")
    native = Native(**fields.pop("native"))
    last = fields.pop("last_attempt", None)
    run = fields.pop("run", None)
    outcomes = tuple((name, _make(e) if e is not None else None) for name, e in fields.pop("outcomes", ()))
    if fields["class_"] not in _TYPES:
        # An open set: a class that this version does not know is never retryable.
        fields["retryable"] = False
    record = _Record(
        native=native,
        run=RunRef(run) if run else None,
        last_attempt=LastAttempt(**last) if last else None,
        outcomes=outcomes,
        **fields,
    )
    if kind == "in-doubt":
        return InDoubtError(record)
    if kind == "partial":
        return PartialError(record)
    if kind == "lost-race":
        return LostRaceError(record)
    if record.code == "bigip.view.not-loaded":
        return NotLoadedError(record)
    return _TYPES.get(record.class_, BigipError)(record)


__all__ = [
    "BigipError",
    "CancelledError",
    "ConflictError",
    "DeadlineError",
    "DeniedError",
    "ExhaustedError",
    "InDoubtError",
    "IntegrityError",
    "InternalError",
    "InvalidError",
    "LastAttempt",
    "LostRaceError",
    "MissingInputError",
    "Native",
    "NotFoundError",
    "NotLoadedError",
    "PartialError",
    "RefusedError",
    "RunRef",
    "StaleError",
    "UnauthenticatedError",
    "UnavailableError",
    "UnsupportedError",
]
