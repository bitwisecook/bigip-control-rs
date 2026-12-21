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
class Try:
    """One failed try of an exchange: its time in milliseconds, class and delivery."""

    at: int
    class_: str
    delivery: str
    code: str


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
    retry_after: float | None = None
    retry_class: str | None = None
    operation: str | None = None
    target: str | None = None
    device: str | None = None
    source: str | None = None
    native: Native = field(default_factory=Native)
    attempts: tuple[Try, ...] = ()
    step: str | None = None
    cause: BigipError | None = None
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
        self.__cause__ = record.cause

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
    def retry_after(self) -> float | None:
        """The delay in seconds of ``after-delay`` advice, else ``None``."""
        return self._record.retry_after

    @property
    def operation(self) -> str | None:
        """The name of the operation, such as ``adaptor.commit``."""
        return self._record.operation

    @property
    def target(self) -> str | None:
        """The object or field that the error is about."""
        return self._record.target

    @property
    def device(self) -> str | None:
        """The authority of the device."""
        return self._record.device

    @property
    def source(self) -> str | None:
        """The layer and the driver, such as ``driver:rest``."""
        return self._record.source

    @property
    def attempts(self) -> tuple[Try, ...]:
        """Each failed try of the exchange, oldest first."""
        return self._record.attempts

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

    @property
    def step(self) -> str | None:
        """The native step that the device refused."""
        return self._record.step


class UnavailableError(BigipError, ConnectionError):
    """The device or a service did not answer, after the retries."""

    def __init__(self, record: _Record) -> None:
        super().__init__(record)
        self.errno = _ERRNO.get(record.code.rsplit(".", 1)[-1], errno.ECONNRESET)
        self.strerror = record.message


_ERRNO = {
    "refused": errno.ECONNREFUSED,
    "no-reply": errno.ETIMEDOUT,
    "lost-reply": errno.ECONNRESET,
}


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


# The codes of the binding protocol, with their class and code of the taxonomy
# (errors.md "Across the bridge"). They go in the next minor version.
_PROTOCOL = {
    "invalid_request": ("invalid", "bigip.protocol.invalid-request"),
    "request_too_large": ("invalid", "bigip.protocol.too-large"),
    "unsupported_version": ("unsupported", "bigip.protocol.version"),
    "unknown_operation": ("unsupported", "bigip.protocol.operation"),
    "edit_refused": ("invalid", "bigip.edit.refused"),
    "deployment_blocked": ("unsupported", "bigip.deploy.blocked"),
    "wrong_device": ("integrity", "bigip.device.identity-changed"),
    "denied": ("denied", "bigip.protocol.denied"),
    "unauthenticated": ("unauthenticated", "bigip.protocol.unauthenticated"),
    "internal_error": ("internal", "bigip.protocol.internal"),
    "driver_error": ("unavailable", "bigip.read.failed"),
}
_TAXONOMY = {code: (class_, code) for class_, code in _PROTOCOL.values()}

# The legacy response classes: a refusal is ``refused``, a busy device is
# ``exhausted``, and a response that no record agrees with is ``internal``.
_MODEL = {
    "Empty": "not-found",
    "NotFound": "not-found",
    "Denied": "denied",
    "Unauthenticated": "unauthenticated",
    "Rejected": "refused",
    "Busy": "exhausted",
    "Unrecognised": "internal",
}

_DELIVERY = {"NotSent": "not-sent", "MaybeDelivered": "maybe-delivered", "Answered": "answered"}


def _legacy(class_: str, code: str, message: str, delivery: str | None = None) -> _Record:
    """The record of an error of a deprecated type. It is never retryable."""
    return _Record(
        code=code,
        class_=class_,
        message=message,
        retry="never",
        delivery=_DELIVERY.get(delivery or "", delivery or "answered"),
        retryable=False,
    )


def _protocol(code: str, classification: str | None) -> tuple[str, str]:
    """The class and the code of the taxonomy for a code of the protocol."""
    class_, taxonomy = _TAXONOMY.get(code) or _PROTOCOL.get(code, ("internal", "bigip.protocol.internal"))
    return _MODEL.get(classification or "", class_), taxonomy


def _name(value: Any, key: str) -> str | None:
    if isinstance(value, dict):
        return value.get(key)
    return value


def _record_from_fields(fields: dict[str, Any]) -> _Record:
    retry = fields.get("retry") or {}
    advice = retry.get("advice", "never") if isinstance(retry, dict) else retry
    seconds = retry.get("seconds") if isinstance(retry, dict) else None
    native = fields.get("native") or {}
    last = fields.get("last_attempt")
    run = fields.get("run")
    cause = fields.get("cause")
    return _Record(
        code=fields.get("code", ""),
        class_=fields.get("class", "internal"),
        message=fields.get("message", ""),
        retry=advice,
        retry_after=float(seconds) if seconds is not None else None,
        delivery=fields.get("delivery", "maybe-delivered"),
        # An open set: a class that this version does not know is never retryable.
        retryable=bool(fields.get("retryable")) and fields.get("class") in _TYPES,
        retry_class=fields.get("retry_class"),
        operation=_name(fields.get("operation"), "name"),
        target=_name(fields.get("target"), "object"),
        device=_name(fields.get("device"), "authority"),
        source=fields.get("source"),
        native=Native(
            status=native.get("status"),
            message_id=native.get("message_id"),
            text=native.get("text") or "",
        ),
        attempts=tuple(
            Try(at=t["at"], class_=t["class"], delivery=t["delivery"], code=t["code"])
            for t in fields.get("attempts") or ()
        ),
        step=fields.get("step"),
        cause=_make(cause) if cause else None,
        run=RunRef(run) if run else None,
        attempt=fields.get("attempt"),
        last_attempt=LastAttempt(class_=last["class"], delivery=last["delivery"], code=last["code"])
        if last
        else None,
        winner=fields.get("winner"),
        outcomes=tuple((name, _make(e) if e is not None else None) for name, e in fields.get("outcomes") or ()),
    )


def _make(fields: dict[str, Any]) -> BigipError:
    """Makes the error of one record of the core: the same record in every binding."""
    if "error" in fields and "version" in fields:
        fields = fields["error"]
    record = _record_from_fields(fields)
    kind = fields.get("kind", "error")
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
    "Try",
    "StaleError",
    "UnauthenticatedError",
    "UnavailableError",
    "UnsupportedError",
]
