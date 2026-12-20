# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Connection and archive options for the BIG-IP adaptor, and the base of your own driver.

A driver that can write also has ``secrets``, the resolver that gets the value of a
:class:`.secrets.SecretToken` immediately before the driver sends it.
"""

from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import InitVar, dataclass, field
from os import PathLike
from typing import TYPE_CHECKING, TypeAlias, Union

from bigip_control.driver.rest import Response

if TYPE_CHECKING:
    from bigip_control.secret import SecretSource

__all__ = [
    "Driver", "Exchange", "IControlRest", "Path", "QKView", "Request", "Response", "SCF", "SSH", "TMSH", "UCS"
]

Path: TypeAlias = Union[str, "PathLike[str]"]


class _HoldsACredential:
    """A driver with a password or a passphrase.

    The credential is not a field, so equality, ``hash``, ``repr`` and
    :func:`dataclasses.asdict` do not use it. A driver cannot be pickled, and a copy is the
    same object. :func:`dataclasses.replace` needs the credential again.
    """

    def __reduce__(self) -> tuple[object, ...]:
        raise TypeError(f"{type(self).__name__} holds a credential, so it cannot be pickled")

    def __copy__(self) -> _HoldsACredential:
        return self

    def __deepcopy__(self, memo: dict[int, object]) -> _HoldsACredential:
        return self


@dataclass(frozen=True)
class IControlRest(_HoldsACredential):
    """Options for iControl REST. The adaptor reads the appliance identity when it connects.

    ``timeout`` is in seconds and must be positive.
    """

    host: str
    username: str
    password: InitVar[str]
    port: int = 443
    verify_tls: bool = True
    timeout: float = 30.0
    secrets: SecretSource | None = field(default=None, repr=False, compare=False)

    def __post_init__(self, password: str) -> None:
        object.__setattr__(self, "_password", password)


@dataclass(frozen=True)
class SSH(_HoldsACredential):
    """Options for SSH.

    ``known_hosts`` is the file of host keys. The driver records the key of a new
    host. It refuses a host if the key is different from the recorded key.
    """

    host: str
    username: str
    password: InitVar[str]
    known_hosts: Path
    port: int = 22
    secrets: SecretSource | None = field(default=None, repr=False, compare=False)

    def __post_init__(self, password: str) -> None:
        object.__setattr__(self, "_password", password)


@dataclass(frozen=True)
class TMSH:
    """Read through tmsh commands, on SSH or on the iControl REST utility endpoint."""

    connection: SSH | IControlRest


@dataclass(frozen=True)
class SCF:
    """Read a saved configuration file."""

    path: Path


@dataclass(frozen=True)
class UCS(_HoldsACredential):
    """Read the supported configuration from a UCS archive."""

    path: Path
    passphrase: InitVar[str | None] = None

    def __post_init__(self, passphrase: str | None) -> None:
        object.__setattr__(self, "_passphrase", passphrase)


def _password(driver: IControlRest | SSH) -> str:
    return driver._password  # type: ignore[attr-defined, no-any-return]


def _passphrase(driver: UCS) -> str | None:
    return driver._passphrase  # type: ignore[attr-defined, no-any-return]


# The credentials are properties, not fields. A class attribute with the name of an InitVar
# would be its default, so each property is set after the class is made.
IControlRest.password = property(_password, doc="The password of the account.")  # type: ignore[assignment, attr-defined]
SSH.password = property(_password, doc="The password of the account.")  # type: ignore[assignment, attr-defined]
UCS.passphrase = property(_passphrase, doc="The passphrase of an encrypted archive, or None.")  # type: ignore[assignment, attr-defined]


@dataclass(frozen=True)
class QKView:
    """Read the supported configuration from a QKView."""

    path: Path


@dataclass(frozen=True)
class Request:
    """One iControl REST request for :meth:`Exchange.send`.

    The body can contain the value of a secret, so ``repr`` does not show it. Do not log it.
    """

    method: str
    #: The path and the query, without the host.
    target: str
    headers: tuple[tuple[str, str], ...]
    content: bytes = field(repr=False)


class Exchange(ABC):
    """The base of an exchange that you write in Python, with your own HTTP client.

    ::

        class SessionExchange(Exchange):
            def __init__(self, session, origin, secrets=None):
                self.session, self.origin, self.secrets = session, origin, secrets

            def send(self, request):
                answer = self.session.request(
                    request.method, self.origin + request.target, data=request.content,
                    headers=dict(request.headers), timeout=30, allow_redirects=False)
                return Response(answer.status_code, tuple(answer.headers.items()), answer.content)

        adaptor = Adaptor.open(
            {"shop": RestDriver(Connection.exchange(SessionExchange(session, "https://bigip.shop.example")))},
            providers=Providers.in_memory().secrets(EnvSecretResolver()),
        )

    The library makes each request, and decodes and checks each answer. The driver adds the
    credentials. It goes to :meth:`bigip_control.Connection.exchange`, for :meth:`bigip_control.Adaptor.open` and
    :meth:`bigip_control.AsyncAdaptor.open`. With ``AsyncAdaptor``, ``send`` can be
    ``async def``: it runs on the event loop of the call. ``Adaptor`` refuses an async ``send``
    when it opens. An estate needs a driver of the library.
    """

    #: Gets the value of a token. The library calls it, and then gives ``send`` a request
    #: that contains the value.
    secrets: SecretSource | None = None

    #: True if ``send`` verifies the certificate of the appliance. The library sends a request
    #: with a secret only through a driver that does, because another host could read it.
    verifies_tls: bool = False

    @abstractmethod
    def send(self, request: Request) -> Response:
        """Send one request one time, and return the answer with any status.

        If this raises an exception, the library reports that the result is not known. It is
        the ``__cause__`` of the :class:`.adaptor.DriverError`.
        """


Driver: TypeAlias = IControlRest | TMSH | SCF | UCS | QKView | Exchange
