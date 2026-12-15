# SPDX-License-Identifier: MIT

"""Read catalogued REST routes through an existing appliance connection."""

import json
from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field

from ._native import ManagedSession, NativeDriverError

QueryValue = str | int | bool


def _query_values(query: Mapping[str, QueryValue]) -> dict[str, str]:
    return {name: str(value).lower() if isinstance(value, bool) else str(value)
            for name, value in sorted(query.items())}


def request_target(
    template: str, *parameters: str, query: Mapping[str, QueryValue] | None = None,
) -> str:
    """Bind a v21 template and query to an encoded request target without a connection."""
    from ._protocol import request

    return request("rest_bind", {
        "route": template, "parameters": parameters, "query": _query_values(query or {}),
    })


@dataclass(frozen=True)
class Response:
    """Native HTTP status, repeated headers and bytes."""

    status: int
    headers: tuple[tuple[str, str], ...]
    content: bytes

    def json(self) -> object:
        """Decode the response body as a Python JSON value."""
        return json.loads(self.content)

    @property
    def text(self) -> str:
        """Decode the response body as UTF-8 text."""
        return self.content.decode("utf-8")


@dataclass(frozen=True)
class Route:
    """A catalogue template with ordered path parameters."""

    _session: ManagedSession = field(repr=False)
    template: str

    def _inspect(self, method: str, parameters: tuple[str, ...], query: Mapping[str, QueryValue]) -> Response:
        from .adaptor import DriverError

        pairs = list(_query_values(query).items())
        try:
            status, headers, content = self._session.inspect(method, self.template, list(parameters), pairs)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error
        return Response(status, tuple(headers), content)

    def request_target(self, *parameters: str, query: Mapping[str, QueryValue] | None = None) -> str:
        """Return the encoded request target for the bound template and supplied arguments."""
        return request_target(self.template, *parameters, query=query)

    def get(
        self,
        *parameters: str,
        select: Sequence[str] = (),
        top: int | None = None,
        query: Mapping[str, QueryValue] | None = None,
    ) -> Response:
        """Read a route, optionally projecting fields or limiting the first page."""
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
        """Read the response headers for a bound route."""
        return self._inspect("HEAD", parameters, query or {})

    def options(self, *parameters: str, query: Mapping[str, QueryValue] | None = None) -> Response:
        """Inspect the methods the appliance advertises for a bound route."""
        return self._inspect("OPTIONS", parameters, query or {})


@dataclass(frozen=True)
class RestClient:
    """An index of the native REST routes on a connected adaptor."""

    _session: ManagedSession = field(repr=False)

    def __getitem__(self, template: str) -> Route:
        return Route(self._session, template)
