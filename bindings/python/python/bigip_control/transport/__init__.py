# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The HTTP exchange interface for user-provided transports."""

from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import dataclass, field

from bigip_control.driver.rest import Response

__all__ = ["Exchange", "Request", "Response"]


@dataclass(frozen=True)
class Request:
    """One iControl REST request for :meth:`Exchange.send`.

    Header pairs retain their order, including repeated names. Header values
    represent bytes as ISO-8859-1 characters. Headers and content can carry secrets.
    Keep them out of logs.
    """

    method: str
    #: The path and the query, without the host.
    target: str
    headers: tuple[tuple[str, str], ...] = field(repr=False)
    content: bytes = field(repr=False)


class Exchange(ABC):
    """The base of an exchange that you write in Python, with your own HTTP client.

    ::

        class SessionExchange(Exchange):
            def __init__(self, session, origin):
                self.session, self.origin = session, origin

            def send(self, request):
                answer = self.session.request(
                    request.method, self.origin + request.target, data=request.content,
                    headers=dict(request.headers), timeout=30, allow_redirects=False)
                return Response(answer.status_code, tuple(answer.headers.items()), answer.content)

        adaptor = Adaptor.open(
            {"shop": RestDriver(Connection.exchange(SessionExchange(session, "https://bigip.shop.example")))},
            providers=Providers.in_memory().secrets(EnvSecretResolver()),
        )

    The library makes each request, and decodes and checks each answer. The driver supplies
    credentials for ordinary calls and preserves Authorization supplied for first contact.
    It goes to :meth:`bigip_control.Connection.exchange`, for :meth:`bigip_control.Adaptor.open` and
    :meth:`bigip_control.AsyncAdaptor.open`. With ``AsyncAdaptor``, ``send`` can be
    ``async def``: it runs on the event loop of the call. ``Adaptor`` refuses an async ``send``
    when it opens.
    """

    #: True if ``send`` verifies the certificate of the appliance. The library sends a request
    #: with a secret only through a driver that does, because another host could read it.
    verifies_tls: bool = False

    @abstractmethod
    def send(self, request: Request) -> Response:
        """Send one request one time, and return the answer with any status.

        If this raises an exception, the library reports that the result is not known. For a
        call on the driver, without an adaptor, it is the ``__cause__`` of the error.
        """

