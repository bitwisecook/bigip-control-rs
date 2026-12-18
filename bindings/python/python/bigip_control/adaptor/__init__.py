# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read managed BIG-IP objects through a REST, tmsh or archive driver."""

from __future__ import annotations

import json
import warnings

from collections.abc import Iterable
from dataclasses import asdict, dataclass, field
from enum import Enum
from typing import TYPE_CHECKING, Generic, TypeVar, cast

from bigip_control import Endpoint
from bigip_control import errors as _errors
from bigip_control.errors import BigipError
from bigip_control import transport
from bigip_control._native import ManagedSession, NativeDriverError
from bigip_control._native import write_secret as _write_secret
from bigip_control.model import Folder, ObjectPath, Partition
from bigip_control.driver.rest import RestClient
from bigip_control.secret import SecretState, SecretToken, _encode, resolve

if TYPE_CHECKING:
    from bigip_control.driver import declared
    from bigip_control.driver import tmsh
    from bigip_control.profile.connections import ConnectionSample
    from bigip_control.driver.declared import Applications, ApplicationRead, Applied, Check
    from bigip_control.model.objects import View
    from bigip_control.profile import TimingSample


class ObjectKind(str, Enum):
    """Deprecated: a kind is text in catalogue form, such as ``"ltm/pool"``.

    This class goes in the next minor version. A family kind ends in ``*`` and
    selects the record type from the fields.
    """

    MONITOR = "ltm/monitor/tcp"
    POOL = "ltm/pool"
    RULE = "ltm/rule"
    VIRTUAL = "ltm/virtual"
    DNS_POOL = "gtm/pool/*"
    WIDE_IP = "gtm/wideip/*"


def _kind(kind: str) -> str:
    """The catalogue form of a kind. A deprecated :class:`ObjectKind` gives a warning."""
    if isinstance(kind, ObjectKind):
        warnings.warn(
            f"ObjectKind is deprecated: give the kind as text, such as {kind.value!r}",
            DeprecationWarning,
            stacklevel=3,
        )
        return kind.value
    return str(kind)


@dataclass(frozen=True)
class ObjectId:
    """The key of an object: its authority, its kind and its name.

    The kind is in catalogue form, such as ``"ltm/pool"``. The name is usually a
    full path, and its first folder is the partition.
    """

    authority: str
    kind: str
    name: str

    @property
    def path(self) -> ObjectPath | None:
        """The full path, or None if the authority did not supply one."""
        try:
            return ObjectPath(self.name)
        except ValueError:
            return None

    @property
    def partition(self) -> Partition | None:
        """The first folder of the name, or None if the name is not a full path."""
        path = self.path
        return path.partition if path is not None else None

    @classmethod
    def from_path(cls, authority: str, kind: str, path: str) -> ObjectId:
        """Build a key from a full path."""
        return cls(authority, _kind(kind), str(ObjectPath(path)))


class ObservationState(str, Enum):
    """What a read established about an object.

    ``UNKNOWN`` does not mean that the object is absent. ``VERSIONED_ABSENT`` is an
    absence with a revision.
    """

    ABSENT = "absent"
    VERSIONED_ABSENT = "versioned_absent"
    PRESENT = "present"
    UNKNOWN = "unknown"


@dataclass(frozen=True)
class Observation:
    """The result of one managed read.

    ``revision`` and ``owner`` are None if the driver does not supply them.
    ``restorable`` is True if ``value`` is sufficient to restore the object.
    """

    state: ObservationState
    revision: str | None = None
    owner: str | None = None
    value: dict[str, object] | None = None
    restorable: bool = False

    @property
    def destination(self) -> Endpoint | None:
        """The destination as an endpoint, or None if the observation does not contain it."""
        value = self.value.get("destination") if self.value is not None else None
        return Endpoint.parse(value) if isinstance(value, str) else None


class DriverError(BigipError, RuntimeError):
    """Deprecated: a read or an operation of a deprecated API that failed.

    It is a :class:`~bigip_control.errors.BigipError`, so ``class_`` and ``retryable()``
    work. For one minor version ``code`` is the code of the binding protocol, for example
    ``denied``, and ``delivery`` is the delivery of the REST layer or None. ``taxonomy_code``
    is the code of the taxonomy. ``classification`` is None if the REST layer does not
    supply it.
    """

    def __init__(
        self, message: str, classification: str | None, delivery: str | None, code: str
    ) -> None:
        class_, taxonomy = _errors._protocol(code, classification)
        BigipError.__init__(self, _errors._legacy(class_, taxonomy, message, delivery))
        self._protocol_code = code
        self._protocol_delivery = delivery
        self.classification = classification

    @property
    def code(self) -> str:  # type: ignore[override]
        """The code of the binding protocol. Deprecated: use ``taxonomy_code``."""
        return self._protocol_code

    @property
    def taxonomy_code(self) -> str:
        """The code of the taxonomy, such as ``bigip.protocol.denied``."""
        return self._record.code

    @property
    def delivery(self) -> str | None:  # type: ignore[override]
        """The delivery of the REST layer, such as ``NotSent``, or None."""
        return self._protocol_delivery

    def __str__(self) -> str:
        return self.message


def _connect(driver: transport.Driver) -> ManagedSession:
    if isinstance(driver, transport.SCF):
        return ManagedSession.open_archive(driver.path, "scf", None)
    if isinstance(driver, transport.UCS):
        return ManagedSession.open_archive(driver.path, "ucs", driver.passphrase)
    if isinstance(driver, transport.QKView):
        return ManagedSession.open_archive(driver.path, "qkview", None)

    if isinstance(driver, transport.RestDriver):
        return ManagedSession.over(driver)

    tmsh = isinstance(driver, transport.TMSH)
    connection = driver.connection if isinstance(driver, transport.TMSH) else driver
    if isinstance(connection, transport.SSH):
        return ManagedSession.connect_ssh(
            (connection.host, connection.port),
            (connection.username, connection.password),
            connection.known_hosts,
        )
    if isinstance(connection, transport.IControlRest):
        return ManagedSession.connect_rest(
            (connection.host, connection.port),
            (connection.username, connection.password),
            connection.verify_tls,
            connection.timeout,
            tmsh,
        )
    raise TypeError("expected an iControl REST, tmsh or archive driver")


class Adaptor:
    """Deprecated: use :meth:`bigip_control.Adaptor.open`, ``adaptor.device`` and ``device.load``.

    This class goes in the next minor version. The constructor opens the connection or the
    archive. ``authority`` is the name of the configuration source in each :class:`ObjectId`.
    """

    def __init__(self, *, driver: transport.Driver, authority: str = "default") -> None:
        warnings.warn(
            "Adaptor(driver=...) is deprecated: use bigip_control.Adaptor.open(profiles), "
            "adaptor.device(authority) and device.load(...)",
            DeprecationWarning,
            stacklevel=2,
        )
        self._authority = authority
        self._driver = driver
        self._is_native_rest = isinstance(driver, (transport.IControlRest, transport.RestDriver))
        try:
            self._session = _connect(driver)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error.__cause__ or error

    def observe(self, object_id: ObjectId, *, fields: Iterable[str]) -> Observation:
        """Read some fields of an object.

        If the driver does not support the projection, the state is UNKNOWN. A read
        that fails raises :class:`DriverError`. An identity from another authority raises
        ValueError.
        """
        if isinstance(fields, str):
            raise TypeError("fields must be an iterable of field names")
        if object_id.authority != self._authority:
            raise ValueError(f"identity does not belong to {self._authority!r}")
        try:
            response = self._session.observe(json.dumps(asdict(object_id)), list(fields))
        except NativeDriverError as error:
            raise DriverError(*error.args) from error.__cause__ or error
        data = json.loads(response)
        data["state"] = ObservationState(data["state"])
        return Observation(**data)

    def tmsh(self, query: tmsh.Query) -> tmsh.Output:
        """Deprecated: use the driver, ``bigip_control.driver.tmsh.read(driver, query)``.

        Read any component of tmsh: its configuration, its state or its manual page.

        The driver can use SSH, iControl REST or your own :class:`.transport.RestDriver`. This
        opens a new connection. To change the device, use a :class:`.tmsh.Writer`.

        Raises TypeError if the driver reads an archive, and :class:`DriverError` if the query
        is not valid or tmsh refuses it.
        """
        from bigip_control.driver.tmsh import read

        warnings.warn(
            "Adaptor.tmsh is deprecated: use the driver, bigip_control.driver.tmsh.read(driver, query)",
            DeprecationWarning,
            stacklevel=2,
        )
        return read(self._driver, query)

    def write_secret(self, kind: str, path: str, field: str, token: SecretToken) -> SecretState:
        """Deprecated: set the field to a token in a transaction, ``tx.secret(key, path, token)``.

        Write a secret to one field of an object that exists.

        ``kind`` is the name of the component, for example ``ltm monitor http``. Only the
        driver gets the value, from its ``secrets``. This then reads the field again, and
        makes sure that the device encrypted the value. It does not save the configuration.

        Raises :class:`.secrets.SecretError` if the value is not available or is not on the
        device, and TypeError if the driver cannot write a secret. A connection that fails
        raises :class:`DriverError`.
        """
        from bigip_control._protocol import request, result
        from bigip_control.estate import _driver

        warnings.warn(
            "write_secret is deprecated: set the field to a token in a transaction, "
            "tx.secret(key, path, token)",
            DeprecationWarning,
            stacklevel=2,
        )
        connection = self._driver.connection if isinstance(self._driver, transport.TMSH) else self._driver
        if not isinstance(connection, (transport.IControlRest, transport.SSH, transport.RestDriver)):
            raise TypeError("an archive cannot be changed")
        target = {"component": kind, "object": path, "field": field}
        with resolve(connection.secrets, token) as value:
            if isinstance(connection, transport.RestDriver):
                try:
                    answer = _write_secret(
                        connection, json.dumps(target), json.dumps(token.to_wire()), value.reveal_bytes())
                except NativeDriverError as error:
                    raise DriverError(*error.args) from error.__cause__ or error
                state = result(json.loads(answer))
            else:
                state = request("secret_write", {
                    "driver": _driver(self._driver), "target": target, "token": token, "value": value.reveal(),
                })
        return SecretState(state["state"])

    def sample_connections(self, listener_port: int) -> ConnectionSample:
        """Read the connections to a listener port through iControl REST.

        Raises TypeError if the driver is not iControl REST, and ValueError if the port
        is not from 0 to 65535. Raises :class:`DriverError` if the role of the account
        cannot do the read, or if the appliance identity changes during it.
        """
        from bigip_control.profile.connections import _connection_sample

        if not self._is_native_rest:
            raise TypeError("connection sampling requires an iControl REST driver")
        if not 0 <= listener_port <= 65535:
            raise ValueError(f"{listener_port} is not a port")
        try:
            response = self._session.connection_sample(listener_port)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error
        return _connection_sample(json.loads(response))

    def _declarative_api(self) -> ManagedSession:
        if not self._is_native_rest:
            raise TypeError("the Declarative API requires an iControl REST driver")
        return self._session

    def declared_applications(self) -> Applications:
        """Read the path of each application of the Declarative API.

        This method and the other ``declared`` methods raise TypeError if the driver is
        not iControl REST, and :class:`DriverError` if the request fails.
        """
        from bigip_control.driver.declared import _applications

        session = self._declarative_api()
        try:
            return _applications(json.loads(session.declared_applications()))
        except NativeDriverError as error:
            raise DriverError(*error.args) from error

    def declared_application(self, application: str) -> ApplicationRead:
        """Read an application, for example ``/Common/shop``, as it is now."""
        from bigip_control.driver.declared import _application_read

        session = self._declarative_api()
        try:
            return _application_read(json.loads(session.declared_application(application)))
        except NativeDriverError as error:
            raise DriverError(*error.args) from error

    def check_declared(self, plan: declared.Plan) -> Check:
        """Find what prevents a plan on this device. Changes nothing."""
        from bigip_control.driver.declared import _check, _pair

        session = self._declarative_api()
        message = json.dumps(_pair(plan.previous, plan.desired), default=_encode)
        try:
            return _check(json.loads(session.check_declared(message)))
        except NativeDriverError as error:
            raise DriverError(*error.args) from error

    def apply_declared(self, plan: declared.Plan, *, only_writer: bool = False) -> Applied:
        """Check a plan, send its request, and compare the result with the declaration.

        Set ``only_writer`` to true only if nothing else changes the application or its
        objects until this method returns. No device is qualified for a write yet. Thus a
        plan that needs a request always raises :class:`DriverError` with the code
        ``deployment_blocked``, and sends nothing.
        """
        from bigip_control._protocol import request
        from bigip_control.driver.declared import _applied, _pair
        from bigip_control.estate import _driver

        self._declarative_api()
        return _applied(request(
            "declared_apply",
            {"driver": _driver(self._driver), **_pair(plan.previous, plan.desired), "only_writer": only_writer},
        ))

    def load(self, kind: str, *, follow: Iterable[str] = (), whole: bool = False) -> View:
        """Read linked objects into one view. See :meth:`.objects.View.load`."""
        from bigip_control.model.objects import View

        return View.load(
            self._driver, kind, authority=self._authority, follow=follow, whole=whole
        )

    @property
    def rest(self) -> RestClient:
        """The catalogued REST routes on the same connection.

        Raises TypeError if the driver is not iControl REST.
        """
        if not self._is_native_rest:
            raise TypeError("REST routes require an iControl REST driver")
        return RestClient(self._session)

    def _identity(self, path: str, kind: str) -> ObjectId:
        return ObjectId(self._authority, kind, str(ObjectPath(path)))

    def resolve(self, identity: ObjectId) -> ManagedObject:
        """Return the handle for an identity.

        Raises ValueError if the identity is from another authority.
        """
        target = self.reference(identity.kind, identity.name)
        if target.id != identity:
            raise ValueError(f"identity does not belong to {self._authority!r}")
        return target

    def virtual_server(self, path: str) -> ManagedVirtualServer:
        """Return a handle for a virtual server. A handle reads nothing until you use a property."""
        return ManagedVirtualServer(self, self._identity(path, "ltm/virtual"))

    def pool(self, path: str) -> ManagedPool:
        """Return a handle for an LTM pool."""
        return ManagedPool(self, self._identity(path, "ltm/pool"))

    def rule(self, path: str) -> ManagedRule:
        """Return a handle for an iRule."""
        return ManagedRule(self, self._identity(path, "ltm/rule"))

    def monitor(self, path: str) -> ManagedMonitor:
        """Return a handle for a TCP monitor."""
        return ManagedMonitor(self, self._identity(path, "ltm/monitor/tcp"))


    def dns_pool(self, path: str) -> ManagedDnsPool:
        """Return a handle for a BIG-IP DNS pool."""
        return ManagedDnsPool(self, self._identity(path, "gtm/pool/*"))

    def wide_ip(self, path: str) -> ManagedWideIp:
        """Return a handle for a wide IP."""
        return ManagedWideIp(self, self._identity(path, "gtm/wideip/*"))

    def reference(self, kind: str, path: str) -> ManagedObject:
        """Return a handle for an object of any kind, also if no driver reads its fields.

        The kind is in catalogue form, such as ``"ltm/pool"``.
        """
        text = _kind(kind)
        factory = next(
            (handle for family, handle in _MANAGED_OBJECTS if text == family or (
                family.endswith("/") and text.startswith(family))),
            ManagedObject,
        )
        return factory(self, self._identity(path, text))


class ProjectionUnavailableError(_errors.NotFoundError):
    """The driver cannot establish the value of a property. ``state`` tells why.

    Deprecated with the API that raises it. It is a
    :class:`~bigip_control.errors.NotFoundError`, and so a ``LookupError``.
    """

    def __init__(self, object_id: ObjectId, property_name: str, state: ObservationState):
        message = f"{object_id.name}.{property_name}: {state.value}"
        super().__init__(_errors._legacy("not-found", "bigip.projection.unavailable", message))
        self.object_id = object_id
        self.property_name = property_name
        self.state = state


@dataclass(frozen=True)
class ManagedObject:
    """A handle: an object identity on an adaptor.

    Each access to a managed property is a new read. If the driver cannot establish
    the value, the property raises :class:`ProjectionUnavailableError`.
    """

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
        """Read some fields in one observation. See :meth:`Adaptor.observe`."""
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
class VirtualReadback:
    """The listener and the linked objects from one read of a virtual server."""

    #: One revision for all the fields.
    revision: str
    #: Listener endpoint.
    destination: Endpoint
    #: Default pool, or None if there is no configured pool.
    pool: ManagedPool | None
    #: Attached iRules in configuration order.
    rules: tuple[ManagedRule, ...]


@dataclass(frozen=True)
class ManagedVirtualServer(ManagedObject):
    """A handle for a virtual server."""

    def read_configuration(self) -> VirtualReadback:
        """Read the destination, the default pool and the iRules with one revision.

        Raises :class:`ProjectionUnavailableError` if the driver cannot establish all
        the fields.
        """
        revision, fields = self._observe_fields("configuration", "destination", "pool", "rule_paths")
        return VirtualReadback(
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
        """The default pool with the property that refers to it, or None if there is none."""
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
    """A link to an object, with the object and the property that it comes from."""

    parent: ManagedObject
    parent_prop: str
    target: _Target


@dataclass(frozen=True)
class ManagedPoolMember:
    """A pool member. ``endpoint`` is None if the address is unresolved."""

    parent: ManagedPool
    name: str
    endpoint: Endpoint | None

    @property
    def parent_prop(self) -> str:
        return "members"


@dataclass(frozen=True)
class PoolReadback:
    """The members and the monitor policy from one read of a pool."""

    revision: str
    members: tuple[ManagedPoolMember, ...]
    monitor_policy: MonitorPolicy


@dataclass(frozen=True)
class ManagedPool(ManagedObject):
    """A handle for an LTM pool."""

    @property
    def members(self) -> tuple[ManagedPoolMember, ...]:
        """The member names, with the endpoint of each resolved member."""
        return self._members(self._property("member_endpoints"))

    @property
    def configured_endpoints(self) -> tuple[Endpoint, ...]:
        """The member names, read as endpoints.

        Raises :class:`ProjectionUnavailableError` if a name is not an address or a DNS
        name. Use :attr:`members` for a pool that has such names.
        """
        return tuple(Endpoint.parse(value) for value in cast(list[str], self._property("members")))

    def read_configuration(self) -> PoolReadback:
        """Read the members and the monitor policy with one revision.

        The REST driver reads members in pages. Thus it reads the policy and the pool
        generation before and after the pages, and rejects a change. Raises
        :class:`ProjectionUnavailableError` if the driver cannot establish a field.
        """
        revision, fields = self._observe_fields("configuration", "member_endpoints", "monitor_policy")
        return PoolReadback(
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
        """The endpoints of the resolved members, in pool order."""
        return tuple(member.endpoint for member in self.members if member.endpoint is not None)

    @property
    def monitors(self) -> tuple[ManagedMonitor, ...]:
        return tuple(self._adaptor.monitor(self._linked_path(path)) for path in self.monitor_policy.monitors)

    @property
    def monitor_policy(self) -> MonitorPolicy:
        return MonitorPolicy._from_projection(cast(dict, self._property("monitor_policy")))


@dataclass(frozen=True)
class ManagedRule(ManagedObject):
    """A handle for an iRule."""

    @property
    def source(self) -> str:
        return cast(str, self._property("source"))

    def sample_timing(self) -> TimingSample:
        """Read the timing counters.

        Raises TypeError if the driver is not iControl REST.
        """
        from bigip_control.profile import _timing_sample

        if not self._adaptor._is_native_rest:
            raise TypeError("rule timing requires an iControl REST driver")
        try:
            response = self._adaptor._session.profile_timing(self.id.name)
        except NativeDriverError as error:
            raise DriverError(*error.args) from error
        return _timing_sample(json.loads(response))


@dataclass(frozen=True)
class MonitorTiming:
    """The interval and the timeout of a monitor in seconds, from one read."""

    revision: str
    interval: int
    timeout: int


@dataclass(frozen=True)
class ManagedMonitor(ManagedObject):
    """A handle for a TCP monitor. ``interval`` and ``timeout`` are in seconds."""

    def read_timing(self) -> MonitorTiming:
        """Read the interval and the timeout with one revision."""
        revision, fields = self._observe_fields("timing", "interval", "timeout")
        return MonitorTiming(revision, cast(int, fields["interval"]), cast(int, fields["timeout"]))

    @property
    def monitor_type(self) -> str:
        """The monitor type from the configuration."""
        return cast(str, self._property("type"))

    @property
    def interval(self) -> int:
        return cast(int, self._property("interval"))

    @property
    def timeout(self) -> int:
        return cast(int, self._property("timeout"))


@dataclass(frozen=True)
class ManagedDnsPool(ManagedObject):
    """A handle for a BIG-IP DNS pool."""

    @property
    def record_type(self) -> str:
        return cast(str, self._property("record_type"))

    @property
    def member_names(self) -> tuple[str, ...]:
        """The member names. Each name includes its server."""
        return tuple(cast(list[str], self._property("members")))


@dataclass(frozen=True)
class ManagedWideIp(ManagedObject):
    """A handle for a wide IP."""

    @property
    def record_type(self) -> str:
        return cast(str, self._property("record_type"))

    @property
    def pools(self) -> tuple[ManagedDnsPool, ...]:
        paths = cast(list[str], self._property("pools"))
        return tuple(self._adaptor.dns_pool(self._linked_path(path)) for path in paths)


# Each handle with its kind, or with its family of kinds when the text ends in "/".
_MANAGED_OBJECTS: tuple[tuple[str, type[ManagedObject]], ...] = (
    ("ltm/virtual", ManagedVirtualServer),
    ("ltm/pool", ManagedPool),
    ("ltm/rule", ManagedRule),
    ("ltm/monitor/", ManagedMonitor),
    ("gtm/pool/", ManagedDnsPool),
    ("gtm/wideip/", ManagedWideIp),
)



@dataclass(frozen=True)
class MonitorPolicy:
    """A parsed monitor expression.

    ``minimum`` is the number of monitors that must succeed, or None if the mode has
    no quorum.
    """

    mode: str
    monitors: tuple[str, ...]
    minimum: int | None

    @classmethod
    def _from_projection(cls, data: dict) -> MonitorPolicy:
        return cls(data["mode"], tuple(data.get("monitors", ())), data.get("minimum"))


def parse_monitor_policy(expression: str) -> MonitorPolicy:
    """Parse a tmsh monitor expression. Opens no connection."""
    from bigip_control._protocol import request

    return MonitorPolicy._from_projection(request("monitor_policy", expression))
