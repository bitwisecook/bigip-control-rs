# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read managed BIG-IP objects through interchangeable drivers."""

from __future__ import annotations

import json

from collections.abc import Iterable
from dataclasses import asdict, dataclass, field
from enum import Enum
from posixpath import join
from typing import cast

from . import Endpoint, drivers
from ._native import ManagedSession, NativeDriverError
from .rest import RestClient


class ObjectKind(str, Enum):
    """Managed object kinds in an estate topology."""

    MONITOR = "monitor"
    POOL = "pool"
    RULE = "rule"
    VIRTUAL = "virtual"
    PROFILE = "profile"
    FIREWALL_POLICY = "firewall_policy"
    WAF_POLICY = "waf_policy"
    DNS_SERVER_VIRTUAL = "dns_server_virtual"
    DNS_POOL = "dns_pool"
    WIDE_IP = "wide_ip"


@dataclass(frozen=True)
class ObjectId:
    """An object path within a partition and configuration authority."""

    authority: str
    partition: str
    kind: ObjectKind
    name: str


class ObservationState(str, Enum):
    """What the driver could establish about a managed object."""

    ABSENT = "absent"
    VERSIONED_ABSENT = "versioned_absent"
    PRESENT = "present"
    UNKNOWN = "unknown"


@dataclass(frozen=True)
class Observation:
    """Qualified values, with revision and ownership when known."""

    state: ObservationState
    revision: str | None = None
    owner: str | None = None
    value: dict[str, object] | None = None
    restorable: bool = False

    @property
    def destination(self) -> Endpoint | None:
        """Return the requested destination as a native endpoint."""
        value = self.value.get("destination") if self.value is not None else None
        return Endpoint.parse(value) if isinstance(value, str) else None


class DriverError(RuntimeError):
    """A failed managed read, with REST classification when available."""

    def __init__(
        self, message: str, classification: str | None, delivery: str | None
    ) -> None:
        super().__init__(message)
        self.classification = classification
        self.delivery = delivery


def _connect(driver: drivers.Driver) -> ManagedSession:
    if isinstance(driver, drivers.SCF):
        return ManagedSession.open_archive(driver.path, "scf", None)
    if isinstance(driver, drivers.UCS):
        return ManagedSession.open_archive(driver.path, "ucs", driver.passphrase)
    if isinstance(driver, drivers.QKView):
        return ManagedSession.open_archive(driver.path, "qkview", None)

    tmsh = isinstance(driver, drivers.TMSH)
    connection = driver.connection if isinstance(driver, drivers.TMSH) else driver
    if isinstance(connection, drivers.SSH):
        return ManagedSession.connect_ssh(
            (connection.host, connection.port),
            (connection.username, connection.password),
            connection.known_hosts,
        )
    if isinstance(connection, drivers.IControlRest):
        return ManagedSession.connect_rest(
            (connection.host, connection.port),
            (connection.username, connection.password),
            connection.verify_tls,
            connection.timeout,
            tmsh,
        )
    raise TypeError("expected an iControl REST, tmsh or archive driver")


class Adaptor:
    """Open a driver and expose the same managed observation API."""

    def __init__(self, *, driver: drivers.Driver, authority: str = "default") -> None:
        self._authority = authority
        self._is_native_rest = isinstance(driver, drivers.IControlRest)
        try:
            self._session = _connect(driver)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error

    def observe(self, object_id: ObjectId, *, fields: Iterable[str]) -> Observation:
        """Read a projection, or return UNKNOWN when it cannot be qualified."""
        if isinstance(fields, str):
            raise TypeError("fields must be an iterable of field names")
        try:
            response = self._session.observe(json.dumps(asdict(object_id)), list(fields))
        except NativeDriverError as error:
            raise DriverError(*error.args) from error
        data = json.loads(response)
        data["state"] = ObservationState(data["state"])
        return Observation(**data)


    @property
    def rest(self) -> RestClient:
        """Address raw catalogue routes through the same REST connection."""
        if not self._is_native_rest:
            raise TypeError("REST routes require an iControl REST driver")
        return RestClient(self._session)

    def _identity(self, path: str, kind: ObjectKind) -> ObjectId:
        parts = path.split("/")
        if not path.startswith("/") or len(parts) < 3 or any(
            part in ("", ".", "..") for part in parts[1:]
        ):
            raise ValueError(f"expected a fully qualified BIG-IP object path: {path!r}")
        return ObjectId(self._authority, parts[1], kind, path)

    def virtual_server(self, path: str) -> ManagedVirtualServer:
        """Return a virtual-server handle. Properties read through this adaptor."""
        return ManagedVirtualServer(self, self._identity(path, ObjectKind.VIRTUAL))

    def pool(self, path: str) -> ManagedPool:
        """Return a pool handle bound to this adaptor."""
        return ManagedPool(self, self._identity(path, ObjectKind.POOL))

    def rule(self, path: str) -> ManagedRule:
        """Return an iRule handle bound to this adaptor."""
        return ManagedRule(self, self._identity(path, ObjectKind.RULE))

    def monitor(self, path: str) -> ManagedMonitor:
        """Return a TCP monitor handle bound to this adaptor."""
        return ManagedMonitor(self, self._identity(path, ObjectKind.MONITOR))


    def dns_pool(self, path: str) -> ManagedDnsPool:
        """Return a BIG-IP DNS pool handle."""
        return ManagedDnsPool(self, self._identity(path, ObjectKind.DNS_POOL))

    def wide_ip(self, path: str) -> ManagedWideIp:
        """Return a BIG-IP DNS Wide IP handle."""
        return ManagedWideIp(self, self._identity(path, ObjectKind.WIDE_IP))

    def reference(self, kind: ObjectKind, path: str) -> ManagedObject:
        """Bind an identity to this adaptor, including kinds without qualified fields."""
        factory = _MANAGED_OBJECTS.get(kind, ManagedObject)
        return factory(self, self._identity(path, kind))


class ProjectionUnavailableError(LookupError):
    """The driver could not establish the requested property."""

    def __init__(self, object_id: ObjectId, property_name: str, state: ObservationState):
        super().__init__(f"{object_id.name}.{property_name}: {state.value}")
        self.object_id = object_id
        self.property_name = property_name
        self.state = state


@dataclass(frozen=True)
class ManagedObject:
    """An object identity bound to a read driver."""

    _adaptor: Adaptor = field(repr=False)
    id: ObjectId

    @property
    def path(self) -> str:
        return self.id.name

    def _property(self, name: str) -> object:
        result = self._adaptor.observe(self.id, fields=(name,))
        if result.state is not ObservationState.PRESENT or result.value is None or name not in result.value:
            raise ProjectionUnavailableError(self.id, name, result.state)
        return result.value[name]

    def _linked_path(self, path: str) -> str:
        return join(self.path.rsplit("/", 1)[0], path)


@dataclass(frozen=True)
class ManagedVirtualServer(ManagedObject):
    """A virtual server whose properties are qualified by the selected driver."""

    @property
    def destination(self) -> Endpoint:
        return Endpoint.parse(cast(str, self._property("destination")))

    @property
    def pool(self) -> ManagedPool | None:
        path = cast(str | None, self._property("pool"))
        return self._adaptor.pool(self._linked_path(path)) if path is not None else None

    @property
    def rule_paths(self) -> tuple[str, ...]:
        return tuple(cast(list[str], self._property("rule_paths")))

    @property
    def rules(self) -> tuple[ManagedRule, ...]:
        return tuple(self._adaptor.rule(self._linked_path(path)) for path in self.rule_paths)


@dataclass(frozen=True)
class ManagedPool(ManagedObject):
    """A pool whose members and monitor policy are read independently."""

    @property
    def members(self) -> tuple[Endpoint, ...]:
        return tuple(Endpoint.parse(value) for value in cast(list[str], self._property("members")))

    @property
    def monitor_policy(self) -> MonitorPolicy:
        return MonitorPolicy._from_projection(cast(dict, self._property("monitor_policy")))


@dataclass(frozen=True)
class ManagedRule(ManagedObject):
    """An iRule reference with readable source."""

    @property
    def source(self) -> str:
        return cast(str, self._property("source"))


@dataclass(frozen=True)
class ManagedMonitor(ManagedObject):
    """A TCP monitor with an interval and timeout in seconds."""

    @property
    def interval(self) -> int:
        return cast(int, self._property("interval"))

    @property
    def timeout(self) -> int:
        return cast(int, self._property("timeout"))


@dataclass(frozen=True)
class ManagedDnsPool(ManagedObject):
    """A BIG-IP DNS pool and its configured member names."""

    @property
    def record_type(self) -> str:
        return cast(str, self._property("record_type"))

    @property
    def member_names(self) -> tuple[str, ...]:
        """Preserve server-qualified member names as returned by the snapshot."""
        return tuple(cast(list[str], self._property("members")))


@dataclass(frozen=True)
class ManagedWideIp(ManagedObject):
    """A Wide IP and its linked BIG-IP DNS pools."""

    @property
    def record_type(self) -> str:
        return cast(str, self._property("record_type"))

    @property
    def pools(self) -> tuple[ManagedDnsPool, ...]:
        paths = cast(list[str], self._property("pools"))
        return tuple(self._adaptor.dns_pool(self._linked_path(path)) for path in paths)


_MANAGED_OBJECTS: dict[ObjectKind, type[ManagedObject]] = {
    ObjectKind.VIRTUAL: ManagedVirtualServer,
    ObjectKind.POOL: ManagedPool,
    ObjectKind.RULE: ManagedRule,
    ObjectKind.MONITOR: ManagedMonitor,
    ObjectKind.DNS_POOL: ManagedDnsPool,
    ObjectKind.WIDE_IP: ManagedWideIp,
}



@dataclass(frozen=True)
class MonitorPolicy:
    """A portable monitor expression and its optional quorum."""

    mode: str
    monitors: tuple[str, ...]
    minimum: int | None

    @classmethod
    def _from_projection(cls, data: dict) -> MonitorPolicy:
        return cls(data["mode"], tuple(data.get("monitors", ())), data.get("minimum"))


def parse_monitor_policy(expression: str) -> MonitorPolicy:
    """Parse an appliance monitor expression without opening a connection."""
    from ._protocol import request

    return MonitorPolicy._from_projection(request("monitor_policy", expression))
