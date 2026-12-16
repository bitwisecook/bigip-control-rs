# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Connection and archive options for the BIG-IP adaptor, and the base of your own driver.

A driver that can write also has ``secrets``, the resolver that gets the value of a
:class:`.secrets.SecretToken` immediately before the driver sends it.
"""

from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import dataclass, field
from os import PathLike
from typing import TYPE_CHECKING, TypeAlias, Union

from .rest import Response

if TYPE_CHECKING:
    from .secrets import SecretSource

Path: TypeAlias = Union[str, "PathLike[str]"]


@dataclass(frozen=True)
class IControlRest:
    """Options for iControl REST. The adaptor reads the appliance identity when it connects.

    ``timeout`` is in seconds and must be positive.
    """

    host: str
    username: str
    password: str = field(repr=False)
    port: int = 443
    verify_tls: bool = True
    timeout: float = 30.0
    secrets: SecretSource | None = field(default=None, repr=False, compare=False)


@dataclass(frozen=True)
class SSH:
    """Options for SSH.

    ``known_hosts`` is the file of host keys. The driver records the key of a new
    host. It refuses a host if the key is different from the recorded key.
    """

    host: str
    username: str
    password: str = field(repr=False)
    known_hosts: Path
    port: int = 22
    secrets: SecretSource | None = field(default=None, repr=False, compare=False)


@dataclass(frozen=True)
class TMSH:
    """Read through tmsh commands, on SSH or on the iControl REST utility endpoint."""

    connection: SSH | IControlRest


@dataclass(frozen=True)
class SCF:
    """Read a saved configuration file."""

    path: Path


@dataclass(frozen=True)
class UCS:
    """Read the supported configuration from a UCS archive."""

    path: Path
    passphrase: str | None = field(default=None, repr=False)


@dataclass(frozen=True)
class QKView:
    """Read the supported configuration from a QKView."""

    path: Path


@dataclass(frozen=True)
class Request:
    """One iControl REST request for :meth:`RestDriver.send`.

    The body can contain the value of a secret, so ``repr`` does not show it. Do not log it.
    """

    method: str
    #: The path and the query, without the host.
    target: str
    headers: tuple[tuple[str, str], ...]
    content: bytes = field(repr=False)


class RestDriver(ABC):
    """The base of a driver that you write in Python, with your own HTTP client.

    ::

        class SessionDriver(RestDriver):
            def __init__(self, session, origin, secrets=None):
                self.session, self.origin, self.secrets = session, origin, secrets

            def send(self, request):
                answer = self.session.request(
                    request.method, self.origin + request.target, data=request.content,
                    headers=dict(request.headers), timeout=30, allow_redirects=False)
                return Response(answer.status_code, tuple(answer.headers.items()), answer.content)

        adaptor = Adaptor(driver=SessionDriver(session, "https://bigip.shop.example", EnvSecretResolver()))

    The library makes each request, and decodes and checks each answer. The driver adds the
    credentials. It is for an :class:`.adaptor.Adaptor` and :meth:`.objects.View.load`. An
    estate and :meth:`.adaptor.Adaptor.apply_declared` need a driver of the library.
    """

    #: Gets the value of a token. The library calls it, and then gives ``send`` a request
    #: that contains the value.
    secrets: SecretSource | None = None

    @abstractmethod
    def send(self, request: Request) -> Response:
        """Send one request one time, and return the answer with any status.

        If this raises an exception, the library reports that the result is not known. It is
        the ``__cause__`` of the :class:`.adaptor.DriverError`.
        """


Driver: TypeAlias = IControlRest | TMSH | SCF | UCS | QKView | RestDriver
