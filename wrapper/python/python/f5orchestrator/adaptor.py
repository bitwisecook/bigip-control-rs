# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read managed BIG-IP objects through interchangeable drivers."""

from __future__ import annotations

import json

from collections.abc import Iterable
from dataclasses import asdict, dataclass, field
from enum import Enum
from typing import TYPE_CHECKING, Generic, TypeVar, cast

from . import Endpoint, drivers
from ._native import ManagedSession, NativeDriverError
from .model import Folder, ObjectPath, Partition
from .rest import RestClient

if TYPE_CHECKING:
    from .connections import ConnectionSample
    from .objects import View
    from .profile import TimingSample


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
    """An object's name within a partition and configuration authority."""

    authority: str
    partition: str
    kind: ObjectKind
    name: str

    @property
    def path(self) -> ObjectPath | None:
        """A qualified path when the authority supplied one."""
        return ObjectPath.from_identity(self.partition, self.name)

    @classmethod
    def from_path(cls, authority: str, kind: ObjectKind, path: str) -> ObjectId:
        """Construct an identity using the path's partition."""
        qualified = ObjectPath(path)
        return cls(authority, qualified.partition, kind, qualified)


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
        self._driver = driver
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


    def sample_connections(self, listener_port: int) -> ConnectionSample:
        """Read both legs of connections to a listener port using native REST.

        Raises DriverError when the role does not permit the read, the driver
        lacks the operation or the appliance identity changes during sampling.
        """
        from .connections import _connection_sample

        try:
            response = self._session.connection_sample(listener_port)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error
        return _connection_sample(json.loads(response))

    def load(self, kind: str, *, follow: Iterable[str] = (), whole: bool = False) -> View:
        """Read linked objects into one view. See :meth:`.objects.View.load`."""
        from .objects import View

        return View.load(
            self._driver, kind, authority=self._authority, follow=follow, whole=whole
        )

    @property
    def rest(self) -> RestClient:
        """Address raw catalogue routes through the same REST connection."""
        if not self._is_native_rest:
            raise TypeError("REST routes require an iControl REST driver")
        return RestClient(self._session)

    def _identity(self, path: str, kind: ObjectKind) -> ObjectId:
        return ObjectId.from_path(self._authority, kind, path)

    def resolve(self, identity: ObjectId) -> ManagedObject:
        """Bind an identity from this authority to its managed object class."""
        target = self.reference(identity.kind, identity.name)
        if target.id != identity:
            raise ValueError(f"identity does not belong to {self._authority!r} and its path partition")
        return target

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
    def path(self) -> ObjectPath:
        return ObjectPath(self.id.name)

    @property
    def partition(self) -> Partition:
        return self.path.partition

    @property
    def folder(self) -> Folder:
        return self.path.folder

    @property
    def name(self) -> str:
        return self.path.name

    def observe(self, *fields: str) -> Observation:
        """Read selected fields and retain revision and availability."""
        return self._adaptor.observe(self.id, fields=fields)

    def _property(self, name: str) -> object:
        result = self._adaptor.observe(self.id, fields=(name,))
        if result.state is not ObservationState.PRESENT or result.value is None or name not in result.value:
            raise ProjectionUnavailableError(self.id, name, result.state)
        return result.value[name]

    def _observe_fields(self, property_name: str, *fields: str) -> tuple[str, dict[str, object]]:
        result = self.observe(*fields)
        if (
            result.state is not ObservationState.PRESENT
            or result.value is None
            or result.revision is None
            or not set(fields) <= result.value.keys()
        ):
            raise ProjectionUnavailableError(self.id, property_name, result.state)
        return result.revision, result.value

    def _linked_path(self, path: str) -> str:
        return self.path.resolve(path)


@dataclass(frozen=True)
class VirtualConfiguration:
    """Listener and linked objects from one managed read of a virtual server."""

    #: Revision confirmed by the driver for the entire read.
    revision: str
    #: Listener endpoint with its optional route domain and port.
    destination: Endpoint
    #: Default pool handle, or None when no pool is configured.
    pool: ManagedPool | None
    #: Attached iRule handles in configuration order.
    rules: tuple[ManagedRule, ...]


@dataclass(frozen=True)
class ManagedVirtualServer(ManagedObject):
    """A virtual server whose properties are qualified by the selected driver."""

    def read_configuration(self) -> VirtualConfiguration:
        """Read the listener, default pool and ordered iRules with one revision."""
        revision, fields = self._observe_fields("configuration", "destination", "pool", "rule_paths")
        return VirtualConfiguration(
            revision=revision,
            destination=Endpoint.parse(cast(str, fields["destination"])),
            pool=self._pool_reference(cast(str | None, fields["pool"])),
            rules=self._rule_references(cast(list[str], fields["rule_paths"])),
        )

    @property
    def destination(self) -> Endpoint:
        return Endpoint.parse(cast(str, self._property("destination")))

    @property
    def pool(self) -> ManagedPool | None:
        return self._pool_reference(cast(str | None, self._property("pool")))

    def _pool_reference(self, path: str | None) -> ManagedPool | None:
        return self._adaptor.pool(self._linked_path(path)) if path is not None else None

    @property
    def pool_link(self) -> ObjectLink[ManagedPool] | None:
        """Return the default pool and the property that references it."""
        pool = self.pool
        return ObjectLink(self, "pool", pool) if pool is not None else None

    @property
    def rule_paths(self) -> tuple[str, ...]:
        return tuple(cast(list[str], self._property("rule_paths")))

    @property
    def rules(self) -> tuple[ManagedRule, ...]:
        return self._rule_references(self.rule_paths)

    def _rule_references(self, paths: Iterable[str]) -> tuple[ManagedRule, ...]:
        return tuple(self._adaptor.rule(self._linked_path(path)) for path in paths)


_Target = TypeVar("_Target", bound=ManagedObject, covariant=True)


@dataclass(frozen=True)
class ObjectLink(Generic[_Target]):
    """A managed object reference with its origin."""

    parent: ManagedObject
    parent_prop: str
    target: _Target


@dataclass(frozen=True)
class ManagedPoolMember:
    """A named member whose address may be unresolved."""

    parent: ManagedPool
    name: str
    endpoint: Endpoint | None

    @property
    def parent_prop(self) -> str:
        return "members"


@dataclass(frozen=True)
class PoolConfiguration:
    """Configured members and monitor policy from one read-only observation."""

    revision: str
    members: tuple[ManagedPoolMember, ...]
    monitor_policy: MonitorPolicy


@dataclass(frozen=True)
class ManagedPool(ManagedObject):
    """An LTM pool with readable members and monitor policy."""

    @property
    def members(self) -> tuple[Endpoint, ...]:
        return tuple(Endpoint.parse(value) for value in cast(list[str], self._property("members")))

    @property
    def named_members(self) -> tuple[ManagedPoolMember, ...]:
        """Read member names and any resolvable endpoints."""
        return self._members(self._property("member_endpoints"))

    def read_configuration(self) -> PoolConfiguration:
        """Read members and monitor policy together.

        REST rechecks the policy and pool generation around the paged
        member read. Raises ProjectionUnavailableError if either field
        cannot be established.
        """
        revision, fields = self._observe_fields("configuration", "member_endpoints", "monitor_policy")
        return PoolConfiguration(
            revision=revision,
            members=self._members(fields["member_endpoints"]),
            monitor_policy=MonitorPolicy._from_projection(cast(dict, fields["monitor_policy"])),
        )

    def _members(self, value: object) -> tuple[ManagedPoolMember, ...]:
        rows = cast(list[dict[str, str | None]], value)
        return tuple(
            ManagedPoolMember(self, cast(str, row["name"]), Endpoint.parse(raw) if (raw := row["endpoint"]) is not None else None)
            for row in rows
        )

    @property
    def destinations(self) -> tuple[Endpoint, ...]:
        """Return the resolvable member endpoints in pool order."""
        return tuple(member.endpoint for member in self.named_members if member.endpoint is not None)

    @property
    def monitors(self) -> tuple[ManagedMonitor, ...]:
        return tuple(self._adaptor.monitor(self._linked_path(path)) for path in self.monitor_policy.monitors)

    @property
    def monitor_policy(self) -> MonitorPolicy:
        return MonitorPolicy._from_projection(cast(dict, self._property("monitor_policy")))


@dataclass(frozen=True)
class ManagedRule(ManagedObject):
    """An iRule reference with readable source."""

    @property
    def source(self) -> str:
        return cast(str, self._property("source"))

    def sample_timing(self) -> TimingSample:
        """Read timing counters through the bound iControl REST adaptor."""
        from .profile import _timing_sample

        if not self._adaptor._is_native_rest:
            raise TypeError("rule timing requires an iControl REST driver")
        try:
            response = self._adaptor._session.profile_timing(self.id.name)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error
        return _timing_sample(json.loads(response))


@dataclass(frozen=True)
class MonitorTiming:
    """Configured probe interval and failure timeout in seconds."""

    revision: str
    interval: int
    timeout: int


@dataclass(frozen=True)
class ManagedMonitor(ManagedObject):
    """A TCP monitor with an interval and timeout in seconds."""

    def read_timing(self) -> MonitorTiming:
        """Read the interval and timeout together, with the observation revision."""
        revision, fields = self._observe_fields("timing", "interval", "timeout")
        return MonitorTiming(revision, cast(int, fields["interval"]), cast(int, fields["timeout"]))

    @property
    def monitor_type(self) -> str:
        """Read the monitor type recorded by the driver."""
        return cast(str, self._property("type"))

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
