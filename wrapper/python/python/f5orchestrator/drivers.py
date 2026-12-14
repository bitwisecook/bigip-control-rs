# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Connection and archive options for the BIG-IP adaptor."""

from dataclasses import dataclass, field
from os import PathLike
from typing import TypeAlias

Path: TypeAlias = str | PathLike[str]


@dataclass(frozen=True)
class IControlRest:
    """Connect to iControl REST and verify the appliance identity."""

    host: str
    username: str
    password: str = field(repr=False)
    port: int = 443
    verify_tls: bool = True
    timeout: float = 30.0


@dataclass(frozen=True)
class SSH:
    """Verify stored SSH host keys and record first-seen keys in known_hosts."""

    host: str
    username: str
    password: str = field(repr=False)
    known_hosts: Path
    port: int = 22


@dataclass(frozen=True)
class TMSH:
    """Read tmsh through SSH or the REST utility carrier."""

    connection: SSH | IControlRest


@dataclass(frozen=True)
class SCF:
    """Read configuration from a saved text snapshot."""

    path: Path


@dataclass(frozen=True)
class UCS:
    """Read supported configuration from a UCS archive."""

    path: Path
    passphrase: str | None = field(default=None, repr=False)


@dataclass(frozen=True)
class QKView:
    """Read supported configuration from a QKView archive."""

    path: Path


Driver: TypeAlias = IControlRest | TMSH | SCF | UCS | QKView
