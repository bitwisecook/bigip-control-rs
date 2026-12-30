# SPDX-License-Identifier: MIT

"""Bounded log evidence for a provisioned BIG-IP source."""

from dataclasses import dataclass
from datetime import datetime, timezone
from enum import StrEnum

from bigip_control._native import Key, _LogReader

__all__ = ["LogBatch", "LogEvidence", "LogKind", "LogOrigin", "LogReader", "LogSource"]

_EPOCH = datetime(1970, 1, 1, tzinfo=timezone.utc)


class LogSource(StrEnum):
    """The native file selected by the host."""

    AUDIT = "audit"
    LTM = "ltm"


class LogKind(StrEnum):
    """A configuration, monitor, session, or continuity signal."""

    CREATED = "created"
    MODIFIED = "modified"
    DELETED = "deleted"
    RENAMED = "renamed"
    MONITOR_UP = "monitor-up"
    MONITOR_DOWN = "monitor-down"
    MONITOR_CHECKING = "monitor-checking"
    MONITOR_UNKNOWN = "monitor-unknown"
    SESSION_ENABLED = "session-enabled"
    SESSION_DISABLED = "session-disabled"
    SESSION_UNKNOWN = "session-unknown"
    INTERRUPTED = "interrupted"
    OVERSIZE_FRAME = "oversize-frame"


@dataclass(frozen=True, slots=True)
class LogOrigin:
    """The verified appliance and native file feeding a reader."""

    source: LogSource
    authority: str
    member: str
    version: str
    build: str


@dataclass(frozen=True, slots=True)
class LogEvidence:
    """A hint or gap with any qualified pool and native member identifier."""

    kind: LogKind
    code: str | None
    pool: Key | None
    member: str | None


@dataclass(frozen=True, slots=True)
class LogBatch:
    """Owned evidence from one provisioned source at a host receipt time."""

    origin: LogOrigin
    received_at: datetime
    evidence: tuple[LogEvidence, ...]


def _receipt(value: datetime) -> tuple[datetime, int]:
    if value.utcoffset() is None:
        raise ValueError("log receipt time must have a timezone")
    utc = value.astimezone(timezone.utc)
    elapsed = utc - _EPOCH
    if elapsed.days < 0:
        raise ValueError("log receipt time precedes the Unix epoch")
    return utc, (elapsed.days * 86_400 + elapsed.seconds) * 1_000_000 + elapsed.microseconds


def _evidence(row: tuple[str, str | None, Key | None, str | None]) -> LogEvidence:
    kind, code, pool, member = row
    return LogEvidence(LogKind(kind), code, pool, member)


class LogReader:
    """A native reader for one newline-framed log. Serialize calls on each reader."""

    __slots__ = ("_native", "_origin")

    def __init__(self, origin: LogOrigin) -> None:
        self._native = _LogReader(
            origin.source, origin.authority, origin.member, origin.version, origin.build
        )
        self._origin = origin

    def push(self, data: bytes, *, received_at: datetime) -> LogBatch:
        """Supply up to 16 KiB from the host transport and return complete hints."""
        utc, micros = _receipt(received_at)
        evidence = tuple(map(_evidence, self._native.push(data, micros)))
        return LogBatch(self._origin, utc, evidence)

    def interrupted(self, *, received_at: datetime) -> LogBatch:
        """Discard an incomplete line and return a gap that requires a reread."""
        utc, micros = _receipt(received_at)
        return LogBatch(self._origin, utc, (_evidence(self._native.interrupted(micros)),))
