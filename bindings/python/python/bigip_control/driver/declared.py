# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Applications of the BIG-IP 21.1 Declarative API.

A :class:`Declaration` holds all the objects of one application. :func:`plan` compares
two declarations, :func:`compare` examines a saved response, and :func:`rehearse` runs a
plan in memory. They open no connection. :func:`applications`, :func:`application` and
:func:`check` read a device through its REST driver. To apply a plan, use a transaction of
the device.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field
from enum import Enum
from typing import Any

from bigip_control import errors as _errors
from bigip_control._native import Providers, RestDriver
from bigip_control.profile import DeviceIdentity


class Action(str, Enum):
    """The request that a plan makes. ``UNCHANGED`` sends no request."""

    CREATE = "create"
    REPLACE = "replace"
    DELETE = "delete"
    UNCHANGED = "unchanged"


class ResourceAction(str, Enum):
    """What a plan does to one resource."""

    ADD = "add"
    UPDATE = "update"
    REMOVE = "remove"
    KEEP = "keep"


class BlockerReason(str, Enum):
    """Why a plan cannot run now."""

    #: No test has proved a write on this device and build.
    UNQUALIFIED = "unqualified"
    #: The plan creates an application that exists.
    EXISTS = "exists"
    #: The plan changes or deletes an application that does not exist.
    ABSENT = "absent"
    #: The device would make the partition, and keep it after a deletion.
    MISSING_PARTITION = "missing_partition"
    #: The application does not have a resource of the previous declaration.
    MISSING_RESOURCE = "missing_resource"
    #: The caller did not set ``only_writer``.
    OTHER_WRITERS = "other_writers"
    #: A resource uses a secret, and the driver cannot get its value.
    SECRET = "secret"


class Doubt(str, Enum):
    """Why a read did not confirm a declared property."""

    #: The read does not contain the property. The device ignores a property that it
    #: does not know.
    NOT_REPORTED = "not_reported"
    #: The read has a different value.
    DIFFERENT = "different"
    #: The read has all the declared entries and also other entries.
    ADDITIONAL = "additional"
    #: The replacement omits the property, and the read still has the previous value.
    #: This value can also be the default.
    KEPT = "kept"


class Fault(str, Enum):
    """What goes wrong in :func:`rehearse`."""

    #: The device refuses the change, and the application stays as it is.
    REFUSE = "refuse"
    #: The device makes the change, and its response does not arrive.
    LOSE_RESPONSE = "lose_response"


class DeclarationReason(str, Enum):
    """Why a declaration or a plan is not valid."""

    PATH = "path"
    KIND = "kind"
    #: The kind is from a response. ``fields["declared"]`` has the correct one.
    RESPONSE_KIND = "response_kind"
    PROPERTIES = "properties"
    NAME = "name"
    READ_ONLY = "read_only"
    PARTITION = "partition"
    #: A field for a secret has a value and not a token.
    SECRET = "secret"
    DUPLICATE = "duplicate"
    SETTING = "setting"
    NO_DECLARATION = "no_declaration"
    #: The two declarations are for different applications.
    APPLICATIONS = "applications"
    #: The two declarations have different settings.
    SETTINGS = "settings"
    #: The plan creates an application without resources.
    NO_RESOURCES = "no_resources"


class Outcome(str, Enum):
    """What a failed change did to the application."""

    #: Something prevented the plan, and no request was sent.
    BLOCKED = "blocked"
    #: The device refused the change, and a read shows the same application.
    REFUSED = "refused"
    #: The application possibly changed. Read it before you do anything else.
    UNCERTAIN = "uncertain"
    #: The connection or a read failed before the change.
    NOT_SENT = "not_sent"


class DeclarationError(_errors.InvalidError):
    """A declaration or a plan that is not valid.

    ``fields`` has the values that the reason refers to, for example ``kind``, ``name``
    and ``property``. It never has the value of a secret.
    """

    def __init__(self, record: _errors._Record, reason: DeclarationReason, fields: Mapping[str, str]) -> None:
        super().__init__(record)
        self.reason = reason
        self.fields = fields


def _not_valid(message: str, reason: DeclarationReason, fields: Mapping[str, str]) -> DeclarationError:
    return DeclarationError(_errors._local("invalid", "bigip.protocol.invalid-request", message), reason, fields)


def _check_settings(settings: Mapping[str, object], fields: set[str]) -> None:
    reserved = settings.keys() & fields
    if reserved:
        setting = min(reserved)
        raise _not_valid(
            f"{setting!r} is not a setting", DeclarationReason.SETTING, {"field": setting})


@dataclass(frozen=True)
class Resource:
    """One object of an application.

    ``kind`` is a REST kind, for example ``tm:ltm:pool``. ``properties`` has the
    ``name`` of the object, or its path below the application, and its other REST properties. A field
    for a secret, for example ``password``, has a token such as
    ``{"secret": "name"}`` and not a value. ``settings`` can have ``fromData`` and
    ``serviceDiscovery``.
    """

    kind: str
    properties: Mapping[str, object]
    settings: Mapping[str, object] = field(default_factory=dict)

    def _message(self) -> dict[str, object]:
        _check_settings(self.settings, {"kind", "properties"})
        return {**self.settings, "kind": self.kind, "properties": dict(self.properties)}


@dataclass(frozen=True)
class Declaration:
    """All the objects of one application.

    ``application`` is a path such as ``/Common/shop``. ``settings`` has the other
    fields that the Declarative API accepts for an application, if you need them.
    """

    application: str
    resources: Sequence[Resource]
    settings: Mapping[str, object] = field(default_factory=dict)

    def _message(self) -> dict[str, object]:
        # /Common/shop has an empty first part.
        root, partition, name = (*self.application.split("/", 2), "", "")[:3]
        if root or not partition or not name:
            raise _not_valid(
                f"{self.application!r} is not an application path such as /Common/shop",
                DeclarationReason.PATH, {"path": self.application},
            )
        _check_settings(self.settings, {"name", "partition", "resources"})
        return {
            **self.settings, "name": name, "partition": partition,
            "resources": [item._message() for item in self.resources],
        }


@dataclass(frozen=True)
class Member:
    """The kind and the name of a resource in an application."""

    kind: str
    name: str


@dataclass(frozen=True)
class Change:
    """What a plan does to one resource. ``properties`` are the ones that an update changes."""

    resource: Member
    action: ResourceAction
    properties: tuple[str, ...]


@dataclass(frozen=True)
class Plan:
    """The difference between two declarations of one application.

    It does not prove that a device will accept the desired declaration.
    """

    application: str
    action: Action
    changes: tuple[Change, ...]
    previous: Declaration | None
    desired: Declaration | None

    def inverse(self) -> Plan:
        """The plan that goes back to the previous declaration.

        Raises :class:`DeclarationError` if this plan deletes an application without
        resources, because the device cannot create it again.
        """
        return plan(self.desired, self.previous)


@dataclass(frozen=True)
class ObservedResource:
    """An object that the device reports. Its properties include defaults and read-only fields."""

    kind: str
    path: str
    properties: Mapping[str, object]


@dataclass(frozen=True)
class ObservedApplication:
    """An application as the device reports it now.

    This is not the declaration that made the application. It shows a later change to an
    object, and can include objects that the device made. ``incomplete`` means that the
    device could not list the objects, so the driver read only the declared objects.
    """

    application: str
    resources: tuple[ObservedResource, ...]
    settings: Mapping[str, object]
    incomplete: bool = False


@dataclass(frozen=True)
class Applications:
    """The paths of the applications, and the device that reported them."""

    device: DeviceIdentity
    applications: tuple[str, ...]


@dataclass(frozen=True)
class ApplicationRead:
    """One application, or None if it does not exist, and the device that reported it."""

    device: DeviceIdentity
    application: ObservedApplication | None


@dataclass(frozen=True)
class Blocker:
    """Why a plan cannot run now. ``str()`` gives the message.

    ``partition`` and ``resource`` are None if the reason does not refer to one.
    """

    reason: BlockerReason
    message: str
    partition: str | None = None
    resource: Member | None = None

    def __str__(self) -> str:
        return self.message


@dataclass(frozen=True)
class Unconfirmed:
    """A declared property that a read did not confirm."""

    resource: Member
    property: str
    doubt: Doubt


@dataclass(frozen=True)
class Comparison:
    """The difference between a declaration and what the device reports.

    ``missing`` are declared resources that the device does not report. ``unexpected`` are
    reported resources that are not in the declaration. The device makes some objects
    itself, for example a node for a pool member. ``incomplete`` means that the device
    could not list the objects. Then ``unexpected`` is empty, but other objects can exist.
    """

    missing: tuple[Member, ...]
    unexpected: tuple[Member, ...]
    unconfirmed: tuple[Unconfirmed, ...]
    incomplete: bool = False

    @property
    def is_confirmed(self) -> bool:
        """True if the read confirmed all the declaration, and the device listed no other resource."""
        return not (self.incomplete or self.missing or self.unexpected or self.unconfirmed)


@dataclass(frozen=True)
class Check:
    """What prevents a plan on a device.

    ``comparison`` is between the previous declaration and the current application. It is
    None if there is no previous declaration or the application does not exist.
    """

    device: DeviceIdentity
    blockers: tuple[Blocker, ...]
    comparison: Comparison | None

    @property
    def ready(self) -> bool:
        """True if nothing prevents the plan."""
        return not self.blockers


@dataclass(frozen=True)
class Applied:
    """A plan that the device accepted.

    ``comparison`` is between the desired declaration and the application after the
    request. It is None after a deletion. The device accepts a property that it does not
    know, so look at ``comparison.unconfirmed`` before you depend on a value.
    """

    device: DeviceIdentity
    application: str
    action: Action
    comparison: Comparison | None


def plan(previous: Declaration | None, desired: Declaration | None) -> Plan:
    """Plan a creation (no ``previous``), a replacement, or a deletion (no ``desired``).

    ``previous`` must be the declaration that made the application. Opens no connection.
    Raises :class:`DeclarationError` if a declaration is not valid, if the two have
    different applications or settings, or if a new application has no resource.
    """
    from bigip_control._protocol import request

    row = request("declared_plan", _pair(previous, desired))
    return Plan(
        application=row["application"],
        action=Action(row["action"]),
        changes=tuple(
            Change(_member(change), ResourceAction(change["action"]), tuple(change["properties"]))
            for change in row["changes"]
        ),
        previous=previous,
        desired=desired,
    )


@dataclass(frozen=True)
class ComparedApplication:
    """An application from a saved response, and its difference from a declaration."""

    application: ObservedApplication
    comparison: Comparison


class ApplyError(_errors.BigipError):
    """A change that did not run, or with a result that is not known.

    ``application`` is None if ``outcome`` is ``NOT_SENT``. ``blockers`` has a value only
    for ``BLOCKED``. ``observed`` is the application after an ``UNCERTAIN`` change, or None
    if it does not exist or the read failed.
    """

    def __init__(
        self, record: _errors._Record, outcome: Outcome, application: str | None,
        blockers: tuple[Blocker, ...], observed: ObservedApplication | None,
    ) -> None:
        super().__init__(record)
        self.outcome = outcome
        self.application = application
        self.blockers = blockers
        self.observed = observed


def compare(declaration: Declaration, response: Mapping[str, object]) -> ComparedApplication:
    """Compare a declaration with a response for its application that you saved.

    Opens no connection. Raises :class:`.errors.InvalidError` if the response is not for
    the application.
    """
    from bigip_control._protocol import request

    row = request("declared_compare", {"declaration": declaration._message(), "response": dict(response)})
    comparison = _comparison(row["comparison"])
    assert comparison is not None
    return ComparedApplication(_observed(row["application"]), comparison)


def rehearse(plan: Plan, *, current: Declaration | None = None, fault: Fault | None = None) -> Applied:
    """Run a plan on a device in memory, with the requests and checks of a real one.

    The device has ``current``, or the previous declaration of the plan if you omit it.
    Opens no connection. The device accepts every declaration, so this does not prove that
    a BIG-IP device does the same. Raises :class:`ApplyError` if the rehearsal fails.
    """
    from bigip_control._protocol import request

    return _applied(request("declared_rehearse", {
        **_pair(plan.previous, plan.desired),
        "current": None if current is None else current._message(),
        "fault": None if fault is None else fault.value,
    }))


def applications(
    driver: RestDriver, *, providers: Providers | None = None, timeout: float | None = None,
) -> Applications:
    """Read the path of each application of the Declarative API.

    The ``providers`` give the password of the account. ``timeout`` is the limit in seconds; after
    it, the read raises ``TimeoutError``. A read that fails raises a
    :class:`~bigip_control.errors.BigipError`.
    """
    from bigip_control._protocol import call

    return _applications(call(driver, "declared_applications", {}, providers, timeout))


def application(
    driver: RestDriver, path: str, *, providers: Providers | None = None, timeout: float | None = None,
) -> ApplicationRead:
    """Read an application, for example ``/Common/shop``, as it is now. See :func:`applications`."""
    from bigip_control._protocol import call

    return _application_read(call(driver, "declared_application", {"application": path}, providers, timeout))


def check(
    driver: RestDriver, plan: Plan, *, providers: Providers | None = None, timeout: float | None = None,
) -> Check:
    """Find what prevents a plan on this device. Changes nothing. See :func:`applications`."""
    from bigip_control._protocol import call

    return _check(call(driver, "declared_check", _pair(plan.previous, plan.desired), providers, timeout))


def _pair(previous: Declaration | None, desired: Declaration | None) -> dict[str, object]:
    return {
        "previous": None if previous is None else previous._message(),
        "desired": None if desired is None else desired._message(),
    }


def _member(row: Mapping[str, Any]) -> Member:
    return Member(row["kind"], row["name"])


def _applications(row: dict[str, Any]) -> Applications:
    return Applications(DeviceIdentity(**row["device"]), tuple(row["applications"]))


def _application_read(row: dict[str, Any]) -> ApplicationRead:
    found = row["application"]
    return ApplicationRead(
        device=DeviceIdentity(**row["device"]),
        application=None if found is None else _observed(found),
    )


def _observed(row: dict[str, Any]) -> ObservedApplication:
    return ObservedApplication(
        application=row["application"],
        resources=tuple(ObservedResource(**resource) for resource in row["resources"]),
        settings=row["settings"],
        incomplete=row["incomplete"],
    )


def _failure(error: dict[str, Any]) -> _errors.BigipError:
    detail = dict(error["detail"])
    record = _errors._record_from_fields(error)
    if "reason" in detail:
        reason = DeclarationReason(detail.pop("reason"))
        return DeclarationError(record, reason, detail)
    observed = detail.get("observed")
    return ApplyError(
        record, Outcome(detail["outcome"]), detail.get("application"), tuple(_blocker(row) for row in detail.get("blockers", ())),
        None if observed is None else _observed(observed),
    )


def _comparison(row: dict[str, Any] | None) -> Comparison | None:
    if row is None:
        return None
    return Comparison(
        missing=tuple(_member(value) for value in row["missing"]),
        unexpected=tuple(_member(value) for value in row["unexpected"]),
        unconfirmed=tuple(
            Unconfirmed(_member(value), value["property"], Doubt(value["doubt"])) for value in row["unconfirmed"]
        ),
        incomplete=row["incomplete"],
    )


def _blocker(row: dict[str, Any]) -> Blocker:
    resource = row.get("resource")
    return Blocker(
        reason=BlockerReason(row["reason"]),
        message=row["message"],
        partition=row.get("partition"),
        resource=None if resource is None else _member(resource),
    )


def _check(row: dict[str, Any]) -> Check:
    return Check(
        device=DeviceIdentity(**row["device"]),
        blockers=tuple(_blocker(value) for value in row["blockers"]),
        comparison=_comparison(row["comparison"]),
    )


def _applied(row: dict[str, Any]) -> Applied:
    return Applied(
        device=DeviceIdentity(**row["device"]),
        application=row["application"],
        action=Action(row["action"]),
        comparison=_comparison(row["comparison"]),
    )
