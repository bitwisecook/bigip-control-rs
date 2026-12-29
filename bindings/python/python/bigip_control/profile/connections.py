# SPDX-License-Identifier: MIT

"""Typed observations of the connection table."""

from collections.abc import Mapping
from dataclasses import dataclass
from datetime import datetime, timedelta, timezone
from enum import StrEnum
from ipaddress import IPv4Address, IPv6Address, ip_address
from typing import Any

from bigip_control._native import Providers, RestDriver
from bigip_control._protocol import call
from bigip_control.profile import DeviceIdentity, _counter


@dataclass(frozen=True)
class ConnectionEndpoint:
    """An IP address with a separate route domain and port."""

    ip: IPv4Address | IPv6Address
    route_domain: int | None
    port: int | None


@dataclass(frozen=True)
class LegCounters:
    """Traffic counters of one leg. The direction is relative to the appliance."""

    bytes_received: int | None
    bytes_sent: int | None
    packets_received: int | None
    packets_sent: int | None


@dataclass(frozen=True)
class Connection:
    """One connection. ``appliance`` and ``origin`` are the optional endpoints on the origin side."""

    client: ConnectionEndpoint
    listener: ConnectionEndpoint
    appliance: ConnectionEndpoint | None
    origin: ConnectionEndpoint | None
    client_leg: LegCounters
    origin_leg: LegCounters
    ip_protocol: int | None
    idle_seconds: int | None
    slot: str | None
    tmm: int | None


@dataclass(frozen=True)
class ConnectionTable:
    """Connections to one listener port, with the warning from the appliance."""

    listener_port: int
    connections: tuple[Connection, ...]
    warning: str | None


@dataclass(frozen=True)
class ConnectionSample:
    """A connection table and the appliance that returned it.

    The appliance identity is the same before and after the read.
    """

    device: DeviceIdentity
    table: ConnectionTable


class ConnectionEnd(StrEnum):
    """The role of an endpoint on one connection leg."""

    CLIENT = "client"
    LISTENER = "listener"
    TRANSLATED_SOURCE = "translated_source"
    ORIGIN = "origin"


@dataclass(frozen=True)
class EndpointMatch:
    """Match an IP, port, or both. An explicit route domain requires an IP."""

    ip: IPv4Address | IPv6Address | None = None
    route_domain: int | None = None
    port: int | None = None

    def _document(self) -> dict[str, object]:
        if self.ip is None:
            if self.route_domain is not None or self.port is None:
                raise ValueError("specify an IP for a route domain or supply a port")
            return {"type": "port", "port": self.port}
        if isinstance(self.ip, IPv6Address) and self.ip.scope_id is not None:
            raise ValueError("give the route domain separately from the IP")
        if self.port is None:
            return {"type": "address", "ip": str(self.ip), "route_domain": self.route_domain}
        return {"type": "socket", "ip": str(self.ip), "route_domain": self.route_domain, "port": self.port}


@dataclass(frozen=True)
class ConnectionLookupSample:
    """A filtered observation on one member. The timestamp is the caller's clock."""

    device: DeviceIdentity
    endpoints: tuple[tuple[ConnectionEnd, EndpointMatch], ...]
    max_rows: int
    read_started_at: datetime
    connections: tuple[Connection, ...]
    warning: str | None


def _endpoint(row: dict[str, Any]) -> ConnectionEndpoint:
    return ConnectionEndpoint(ip_address(row["ip"]), row["route_domain"], row["port"])


def _connection(row: dict[str, Any]) -> Connection:
    return Connection(
        client=_endpoint(row["client"]),
        listener=_endpoint(row["listener"]),
        appliance=_endpoint(row["appliance"]) if row["appliance"] is not None else None,
        origin=_endpoint(row["origin"]) if row["origin"] is not None else None,
        client_leg=LegCounters(**{field: _counter(raw) for field, raw in row["client_leg"].items()}),
        origin_leg=LegCounters(**{field: _counter(raw) for field, raw in row["origin_leg"].items()}),
        ip_protocol=row["ip_protocol"],
        idle_seconds=_counter(row["idle_seconds"]),
        slot=row["slot"],
        tmm=_counter(row["tmm"]),
    )


def _connection_sample(row: dict[str, Any]) -> ConnectionSample:
    table = row["table"]
    return ConnectionSample(
        device=DeviceIdentity(**row["device"]),
        table=ConnectionTable(
            listener_port=table["query"]["listener_port"],
            connections=tuple(_connection(value) for value in table["connections"]),
            warning=table["warning"],
        ),
    )


def sample_connections(
    driver: RestDriver, listener_port: int, *, providers: Providers | None = None, timeout: float | None = None,
) -> ConnectionSample:
    """Read the connections to a listener port.

    The ``providers`` give the password of the account. ``timeout`` is the limit in seconds; after
    it, the read raises ``TimeoutError``. Raises a :class:`~bigip_control.errors.BigipError` if the
    role of the account cannot do the read, or if the identity of the appliance changes during it.
    """
    return _connection_sample(call(driver, "connection_sample", {"listener_port": listener_port}, providers, timeout))


def lookup_connections(
    driver: RestDriver, endpoints: Mapping[ConnectionEnd, EndpointMatch], *, max_rows: int,
    providers: Providers | None = None, timeout: float | None = None,
) -> ConnectionLookupSample:
    """Read connections matching every endpoint filter in one native REST lookup.

    Match the client, listener, translated source, or origin by IP, port, or both.
    Supply a positive row budget. An over-budget or out-of-scope reply raises BigipError.
    """
    row = call(driver, "connection_lookup", {
        "endpoints": {end.value: match._document() for end, match in endpoints.items()},
        "max_rows": max_rows,
    }, providers, timeout)
    timestamp = row["read_started_at"]
    return ConnectionLookupSample(
        device=DeviceIdentity(**row["device"]),
        endpoints=tuple(
            (ConnectionEnd(end), EndpointMatch(
                ip_address(match["ip"]) if "ip" in match else None, match.get("route_domain"), match.get("port"),
            ))
            for end, match in row["query"]["endpoints"].items()
        ),
        max_rows=row["query"]["max_rows"],
        read_started_at=datetime.fromtimestamp(timestamp["secs_since_epoch"], timezone.utc)
        + timedelta(microseconds=timestamp["nanos_since_epoch"] // 1000),
        connections=tuple(_connection(value) for value in row["connections"]),
        warning=row["warning"],
    )
