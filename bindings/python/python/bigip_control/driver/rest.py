# SPDX-License-Identifier: MIT

"""Read catalogued REST routes on the connection of a REST driver."""

import json
from base64 import b64decode
from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone
from enum import StrEnum
from typing import Literal

from bigip_control._native import (
    Key, Observation, Providers, RestDriver, View, _InventorySet, _ProjectedSnapshot,
    inventory_rest, inventory_set_rest, inventory_snapshot_rest, rrd_history_rest,
)
from bigip_control._native import (
    InventoryCursor as InventoryCursor,
    InventoryPage as InventoryPage,
    InventoryScan as InventoryScan,
)
from bigip_control.model._kinds import Object
from bigip_control.profile import DeviceIdentity

from .inventory_search import (
    InventoryAddress as InventoryAddress,
    InventoryField as InventoryField,
    InventoryName as InventoryName,
    InventorySearchCriterion as InventorySearchCriterion,
    _criteria,
)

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
class RestInventory:
    """Selected observations from one verified running member, for discovery."""

    authority: str
    member: str
    version: str
    build: str
    read_at: datetime
    observations: tuple[Observation, ...]


def inventory(
    driver: RestDriver,
    *,
    authority: str,
    kind: str,
    partition: str,
    fields: Sequence[str] = (),
    page_size: int = 100,
    max_rows: int = 1000,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> RestInventory:
    """Project one REST collection. An over-budget collection raises an SDK error.

    An empty field selection reads identity and object generations. A missing
    row does not establish absence. The result owns its observations.
    """
    request = InventoryRequest(authority, kind, partition, fields, page_size, max_rows)
    return _capture(inventory_rest(driver, *request._projection(), providers, timeout))


def _capture(reply: tuple[str, str, str, str, int, list[Observation]]) -> RestInventory:
    authority, member, version, build, millis, observations = reply
    return RestInventory(
        authority, member, version, build, datetime.fromtimestamp(millis / 1000, tz=timezone.utc), tuple(observations),
    )


class RRDDataset(StrEnum):
    """A fixed device-wide round-robin database (RRD)."""

    CPU = "cpu"
    MEMORY = "memory"
    THROUGHPUT = "throughput"
    CONNECTIONS = "connections"


@dataclass(frozen=True)
class RRDQuery:
    """One AVERAGE history window. Start is exclusive and end is inclusive."""

    dataset: RRDDataset
    start: datetime
    end: datetime
    resolution_seconds: int


@dataclass(frozen=True)
class RRDRow:
    """Two readings in the sample's column order. Unknown values are None."""

    time: datetime
    values: tuple[float | None, float | None]


@dataclass(frozen=True)
class RRDSample:
    """A bounded history from one verified member and software build."""

    device: DeviceIdentity
    query: RRDQuery
    read_started_at: datetime
    columns: tuple[str, str]
    observed_step_seconds: int | None
    rows: tuple[RRDRow, ...]


def rrd_history(
    driver: RestDriver, query: RRDQuery, *, providers: Providers | None = None,
    timeout: float | None = None,
) -> RRDSample:
    """Read RRD history over a trusted connection with REST shell utility access.

    Use timezone-aware datetimes at whole-second precision. The returned dates
    are UTC. A limit in seconds raises TimeoutError if the caller's wait ends.
    """
    def seconds(when: datetime) -> int:
        if when.utcoffset() is None:
            raise ValueError("RRD history requires timezone-aware timestamps")
        delta = when - datetime(1970, 1, 1, tzinfo=timezone.utc)
        if delta.microseconds or delta.days < 0:
            raise ValueError("RRD history requires positive timestamps at whole-second precision")
        return delta.days * 86_400 + delta.seconds

    identity, started, columns, step, rows = rrd_history_rest(
        driver, query.dataset, seconds(query.start), seconds(query.end),
        query.resolution_seconds, providers, timeout,
    )
    utc_query = RRDQuery(
        query.dataset, query.start.astimezone(timezone.utc), query.end.astimezone(timezone.utc), query.resolution_seconds,
    )
    return RRDSample(
        DeviceIdentity(*identity), utc_query, datetime(1970, 1, 1, tzinfo=timezone.utc) + timedelta(milliseconds=started),
        columns, step,
        tuple(RRDRow(datetime.fromtimestamp(when, tz=timezone.utc), values) for when, values in rows),
    )


@dataclass(frozen=True)
class InventoryRequest:
    """One bounded projection of a catalogue kind in an exact partition."""

    authority: str
    kind: str
    partition: str
    fields: Sequence[str] = ()
    page_size: int = 100
    max_rows: int = 1000

    def _projection(self) -> tuple[str, str, str, list[str], int, int]:
        if isinstance(self.fields, str):
            raise TypeError("fields must be a sequence of catalogue field names")
        if type(self.page_size) is not int or not 1 <= self.page_size <= 500:
            raise ValueError("page_size must be an integer from 1 through 500")
        if type(self.max_rows) is not int or self.max_rows <= 0:
            raise ValueError("max_rows must be a positive integer")
        return self.authority, self.kind, self.partition, list(self.fields), self.page_size, self.max_rows


@dataclass(frozen=True)
class InventoryLink:
    """A direct target of the captured view, or the reason it is unresolved."""

    target: Object | None
    reason: Literal["not-configured", "not-found", "not-loaded"] | None


@dataclass(frozen=True)
class InventorySnapshot:
    """One immutable discovery view across projected REST captures."""

    view: View
    member: str
    version: str
    build: str
    read_at: datetime
    _native: _ProjectedSnapshot = field(repr=False, compare=False)

    def link(self, source: Key, field: str) -> InventoryLink:
        """Follow one direct catalogue field in the same captured view."""
        target, reason = self._native.link(source, field)
        return InventoryLink(target, reason)

    def scan(
        self,
        kind: str,
        *,
        partition: str | None = None,
        fields: Sequence[str] | None = None,
        timeout: float | None = None,
    ) -> InventoryScan:
        """Index a local query.

        None keeps all observed fields. An empty sequence keeps identity and
        provenance. The scan outlives the snapshot and sends no device requests.
        """
        if isinstance(fields, str):
            raise TypeError("fields must be a sequence of catalogue field names")
        return self._native.scan(kind, partition, None if fields is None else list(fields), timeout)

    def search(
        self,
        *criteria: InventorySearchCriterion,
        kind: str | None = None,
        partition: str | None = None,
        fields: Sequence[str] | None = None,
        timeout: float | None = None,
    ) -> InventoryScan:
        """Search the pinned revision without contacting the source.

        All criteria must match. Field projection applies to the returned rows.
        The returned scan can outlive this snapshot.
        """
        if isinstance(fields, str):
            raise TypeError("fields must be a sequence of catalogue field names")
        query = {"kind": kind, "partition": partition, "criteria": _criteria(criteria),
                 "fields": None if fields is None else list(fields)}
        return self._native.search(json.dumps(query), timeout)


def inventory_snapshot(
    driver: RestDriver,
    projections: Sequence[InventoryRequest],
    *,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> InventorySnapshot:
    """Read projections from one authority and one physical member/build.

    This synchronous call applies the timeout to the whole capture. The view
    owns the evidence and can outlive the driver. Duplicate keys fail.
    Collections may finish at different times and a missing row does not
    establish absence.
    """
    snapshot = inventory_snapshot_rest(
        driver, [request._projection() for request in projections], providers, timeout,
    )
    return _snapshot(snapshot)


def _snapshot(snapshot: _ProjectedSnapshot) -> InventorySnapshot:
    return InventorySnapshot(
        snapshot.view, snapshot.member, snapshot.version, snapshot.build,
        datetime.fromtimestamp(snapshot.read_at_ms / 1000, tz=timezone.utc), snapshot,
    )


@dataclass(frozen=True)
class InventoryScope:
    """One exact collection in an inventory set's original plan."""

    kind: str
    partition: str


@dataclass(frozen=True)
class InventorySet:
    """A fixed capture plan with a connection to one verified REST member."""

    _native: _InventorySet = field(repr=False)

    def refresh(self, scopes: Sequence[InventoryScope], *, timeout: float | None = None) -> None:
        """Reread the selected collections and publish one revision on success.

        An empty selection makes no device request. A failed or timed-out
        refresh retains the previous revision. A concurrent call may report
        that the set is busy.
        """
        self._native.refresh([(scope.kind, scope.partition) for scope in scopes], timeout)

    def snapshot(self, *, timeout: float | None = None) -> InventorySnapshot:
        """Open an immutable snapshot for local queries, without a device request."""
        return _snapshot(self._native.snapshot(timeout))

    def projection(self, scope: InventoryScope) -> RestInventory:
        """Copy one retained capture and its observation time, without device I/O."""
        return _capture(self._native.projection(scope.kind, scope.partition))


def inventory_set(
    driver: RestDriver,
    projections: Sequence[InventoryRequest],
    *,
    providers: Providers | None = None,
    timeout: float | None = None,
) -> InventorySet:
    """Capture a fixed plan of distinct collections for one authority.

    Refresh reuses the same connection, field projections and row budgets.
    Returned snapshots and projections can outlive the set.
    """
    if not projections:
        raise ValueError("an inventory set needs a collection")
    return InventorySet(inventory_set_rest(
        driver, [request._projection() for request in projections], providers, timeout,
    ))


@dataclass(frozen=True)
class Route:
    """A route template of the catalogue, on a driver.

    The path parameters of each call are in template order. The ``providers`` give the password
    of the account. ``timeout`` is the limit of one call in seconds; after it, the call raises
    ``TimeoutError`` and sends nothing more::

        reply = Route(driver, "/mgmt/tm/ltm/pool/{resource-id}", providers=providers).get("/Common/web")

    A response with any status is a result. A call raises a
    :class:`~bigip_control.errors.BigipError` if the device does not answer, or if another
    device answers during the call.
    """

    driver: RestDriver = field(repr=False)
    template: str
    providers: Providers | None = field(default=None, kw_only=True, repr=False)
    timeout: float | None = field(default=None, kw_only=True)

    def _inspect(self, method: str, parameters: tuple[str, ...], query: Mapping[str, QueryValue]) -> Response:
        from bigip_control._protocol import call

        reply = call(self.driver, "rest_inspect", {
            "method": method, "route": self.template, "parameters": parameters, "query": _query_values(query),
        }, self.providers, self.timeout)
        encoded = reply["body"] if reply["encoding"] == "base64" else reply.get("body_base64", "")
        headers = tuple((name, value) for name, value in reply["headers"])
        return Response(reply["status"], headers, b64decode(encoded))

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
