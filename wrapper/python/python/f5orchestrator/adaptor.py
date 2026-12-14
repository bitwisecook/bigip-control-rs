# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read managed BIG-IP objects through interchangeable drivers."""

import json
from collections.abc import Iterable
from dataclasses import asdict, dataclass
from enum import Enum

from . import Endpoint, drivers
from ._native import ManagedSession, NativeDriverError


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

    def __init__(self, *, driver: drivers.Driver) -> None:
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
