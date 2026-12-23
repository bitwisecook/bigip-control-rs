# SPDX-License-Identifier: MIT

"""Typed observations of the connection table."""

from dataclasses import dataclass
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
