# SPDX-License-Identifier: MIT

"""Read catalogued REST routes on the connection of an adaptor."""

import json
from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field

from bigip_control._native import ManagedSession, NativeDriverError

QueryValue = str | int | bool


def _query_values(query: Mapping[str, QueryValue]) -> dict[str, str]:
    return {name: str(value).lower() if isinstance(value, bool) else str(value)
            for name, value in sorted(query.items())}


def request_target(
    template: str, *parameters: str, query: Mapping[str, QueryValue] | None = None,
) -> str:
    """Encode a v21 route template, its parameters and a query. Opens no connection."""
    from bigip_control._protocol import request

    return request("rest_bind", {
        "route": template, "parameters": parameters, "query": _query_values(query or {}),
    })


@dataclass(frozen=True)
class Response:
    """The native HTTP status, headers and body.

    A header name can occur more than one time.
    """

    status: int
    headers: tuple[tuple[str, str], ...] = field(repr=False)
    content: bytes = field(repr=False)

    def json(self) -> object:
        """Decode the body as JSON."""
        return json.loads(self.content)

    @property
    def text(self) -> str:
        """The body as UTF-8 text."""
        return self.content.decode("utf-8")


@dataclass(frozen=True)
class Route:
    """A route template of the catalogue. The path parameters of each call are in template order."""

    _session: ManagedSession = field(repr=False)
    template: str

    def _inspect(self, method: str, parameters: tuple[str, ...], query: Mapping[str, QueryValue]) -> Response:
        from bigip_control.adaptor import DriverError

        pairs = list(_query_values(query).items())
        try:
            status, headers, content = self._session.inspect(method, self.template, list(parameters), pairs)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error
        return Response(status, tuple(headers), content)

    def request_target(self, *parameters: str, query: Mapping[str, QueryValue] | None = None) -> str:
        """Encode the request target of this route. Opens no connection."""
        return request_target(self.template, *parameters, query=query)

    def get(
        self,
        *parameters: str,
        select: Sequence[str] = (),
        top: int | None = None,
        query: Mapping[str, QueryValue] | None = None,
    ) -> Response:
        """Send a GET request.

        ``select`` gives the field names. ``top`` limits the first page only.
        """
        if isinstance(select, str):
            raise TypeError("select must be a sequence of field names")
        options = dict(query or {})
        if select:
            if "$select" in options:
                raise ValueError("specify select or $select once")
            options["$select"] = ",".join(select)
        if top is not None:
            if "$top" in options:
                raise ValueError("specify top or $top once")
            if type(top) is not int or top <= 0:
                raise ValueError("top must be a positive integer")
            options["$top"] = top
        return self._inspect("GET", parameters, options)

    def head(self, *parameters: str, query: Mapping[str, QueryValue] | None = None) -> Response:
        """Send a HEAD request."""
        return self._inspect("HEAD", parameters, query or {})

    def options(self, *parameters: str, query: Mapping[str, QueryValue] | None = None) -> Response:
        """Send an OPTIONS request. The response gives the methods that the appliance supports."""
        return self._inspect("OPTIONS", parameters, query or {})


@dataclass(frozen=True)
class RestClient:
    """The REST routes of a connected adaptor. Index it with a route template."""

    _session: ManagedSession = field(repr=False)

    def __getitem__(self, template: str) -> Route:
        return Route(self._session, template)
