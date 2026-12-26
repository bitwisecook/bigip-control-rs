# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Previews, checks and fixture transactions for an estate."""

import json

from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass, field, fields
from enum import Enum
from ipaddress import IPv4Address, IPv4Network, IPv6Address, IPv6Network
from typing import Literal, TypedDict, cast

from bigip_control import ArchiveDriver, Endpoint, Providers, RestDriver, TmshDriver
from bigip_control._native import invoke_drivers
from bigip_control._protocol import request as _request, result as _result
from bigip_control.model import MonitorPolicy, ObjectId
from bigip_control.secret import SecretMap, SecretToken, _encode


@dataclass(frozen=True)
class Authority:
    kind: Literal["ltm", "dns", "waf", "firewall"]
    writer: str
    members: Sequence[str]


@dataclass(frozen=True)
class ServingPath:
    name: str
    listener: ObjectId
    dns_member: ObjectId


@dataclass(frozen=True, kw_only=True)
class PoolMemberSpec:
    """A desired pool member with an optional member name."""

    address: Endpoint
    name: str | None = None


@dataclass(frozen=True, kw_only=True)
class PoolConfiguration:
    """Desired LTM members and optional monitor policy."""

    members: Sequence[Endpoint | PoolMemberSpec]
    monitor_policy: MonitorPolicy | None = None


@dataclass(frozen=True, kw_only=True)
class ListenerConfiguration:
    """The desired destination of a listener, with its optional linked objects."""

    destination: Endpoint
    pool: str | ObjectId | None = None
    rules: Sequence[str | ObjectId] | None = None


@dataclass(frozen=True, kw_only=True)
class MonitorConfiguration:
    """The interval and timeout of a TCP monitor, in seconds."""

    interval: int
    timeout: int


@dataclass(frozen=True, kw_only=True)
class DNSConfiguration:
    """The record type of a DNS pool or a wide IP."""

    record_type: str


@dataclass(frozen=True, kw_only=True)
class RuleConfiguration:
    """The source text of a desired iRule."""

    source: str


Configuration = PoolConfiguration | ListenerConfiguration | MonitorConfiguration | DNSConfiguration | RuleConfiguration


@dataclass(frozen=True)
class DesiredObject:
    id: ObjectId
    desired: Configuration | Mapping[str, object]
    requires: Sequence[ObjectId] = ()
    borrowed: bool = False

    def __post_init__(self) -> None:
        # The kinds, or families of kinds when the text ends in "/", that each configuration describes.
        supported = {
            PoolConfiguration: ("ltm/pool",),
            ListenerConfiguration: ("ltm/virtual", "gtm/server/virtual-servers"),
            MonitorConfiguration: ("ltm/monitor/",),
            DNSConfiguration: ("gtm/pool/", "gtm/wideip/"),
            RuleConfiguration: ("ltm/rule",),
        }
        kind = self.id.kind
        families = supported.get(type(self.desired), ())
        matches = any(kind == family or (family.endswith("/") and kind.startswith(family)) for family in families)
        if not isinstance(self.desired, Mapping) and not matches:
            raise ValueError(f"{type(self.desired).__name__} does not describe {kind}")


@dataclass(frozen=True)
class Manifest:
    """The desired topology of an estate."""

    application: str
    revision: str
    authorities: Mapping[str, Authority]
    sites: Sequence[ServingPath]
    publication: ObjectId
    objects: Sequence[DesiredObject]


ManifestInput = Manifest | Mapping[str, object]


def _configuration(value: object) -> object:
    if isinstance(value, Endpoint):
        return value.to_wire()
    if isinstance(value, (IPv4Address, IPv6Address, IPv4Network, IPv6Network)):
        return str(value)
    if isinstance(value, ObjectId):
        return value.name
    if isinstance(value, MonitorPolicy):
        policy: dict[str, object] = {"mode": value.mode}
        if value.monitors:
            policy["monitors"] = list(value.monitors)
        if value.minimum is not None:
            policy["minimum"] = value.minimum
        return policy
    if isinstance(value, PoolMemberSpec):
        address = value.address.to_wire()
        return address if value.name is None else {"name": value.name, "address": address}
    if isinstance(value, RuleConfiguration):
        return {"apiAnonymous": value.source}
    if isinstance(value, (PoolConfiguration, ListenerConfiguration, MonitorConfiguration, DNSConfiguration)):
        return {
            attribute.name: _configuration(current)
            for attribute in fields(value)
            if (current := getattr(value, attribute.name)) is not None
        }
    if isinstance(value, Mapping):
        return {key: _configuration(field) for key, field in value.items()}
    if isinstance(value, (list, tuple)):
        return [_configuration(item) for item in value]
    return value


def _manifest_input(manifest: ManifestInput) -> dict[str, object]:
    if not isinstance(manifest, Manifest):
        return dict(manifest)
    return {
        "application": manifest.application,
        "revision": manifest.revision,
        "authorities": {name: asdict(authority) for name, authority in manifest.authorities.items()},
        "sites": [asdict(site) for site in manifest.sites],
        "publication": asdict(manifest.publication),
        "objects": [
            {
                "id": asdict(item.id),
                "desired": _configuration(item.desired),
                "requires": [asdict(dependency) for dependency in item.requires],
                "borrowed": item.borrowed,
            }
            for item in manifest.objects
        ],
    }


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
    """The state of an object in a fixture.

    ``restorable`` is True if ``value`` is sufficient to restore the object.
    """

    state: ObservationState
    revision: str | None = None
    owner: str | None = None
    value: dict[str, object] | None = None
    restorable: bool = False


@dataclass(frozen=True)
class ObservedObject:
    """Records what was known about one BIG-IP object.

    A :term:`manifest` says what should exist. An ``ObservedObject`` gives
    the :term:`preview` something to compare that desired configuration with.
    Its :class:`~bigip_control.model.ObjectId` names the system responsible
    for the object, the kind of object, and its name. Its :class:`Observation`
    says what was established about that object. The planner needs both because
    two systems can each have a pool named ``/Common/checkout-backend``.

    .. rubric:: Is this live?

    An :term:`observation` is a record of what one read established at the
    time. In the example below, the records come from a :term:`fixture`, a
    prepared example with invented starting data. An ``ObservedObject`` does
    not contact a device, keep itself current, or store a read timestamp. It can
    carry a :term:`revision` from the source. A revision identifies a version,
    even when it does not tell you when the read happened.

    If you need a fresh preview from devices, use :meth:`Estate.preview` with
    a driver for each :term:`authority`. That path reads through the drivers and
    returns a plan and any read problems. The standalone :func:`preview` used
    here compares the manifest against the records you pass in, with no network
    connection.

    .. rubric:: Where it fits

    The collection of starting observations is the :term:`baseline`.
    A :class:`FixtureBackend` is a :term:`backend` that keeps the example
    configuration in memory. It gives the deployment something to read and
    change without using a real device. It can also refuse a step, so you can
    see what the deployment would undo. Running that procedure against the
    simulated target is a :term:`rehearsal`.

    .. graphviz:: /diagrams/estate-observation.dot
       :alt: The object identity and read result form a baseline record. The
             preview compares it with the requested configuration and produces
             a proposed step.

    .. rubric:: Preview and rehearse a backend pool

    The manifest asks BIG-IP to create a :term:`backend pool` for the
    checkout servers. The fixture backend simulates the system that manages
    the pool. Compare these two starting observations
    before deciding what can happen:

    * ``VERSIONED_ABSENT``: the starting evidence says the pool is absent at
      a known revision. The preview can propose creating it.
    * ``UNKNOWN``: the evidence does not establish whether the pool exists.
      The preview blocks the step. It does not treat an unanswered read as
      proof of absence.

    A preview only proposes a step. A :term:`state transition` happens when the
    rehearsal applies it. On success, the pool becomes present in memory. If
    the later DNS publication fails, :term:`rollback` removes the newly created
    pool so its final observation again reports absence. You can compare the
    starting record with the one in :attr:`RehearsalResult.observed`.

    .. graphviz:: /diagrams/estate-pool-rehearsal.dot
       :alt: The simulated pool starts absent and becomes present when created.
             If the later DNS step refuses, rollback removes the pool and
             returns it to an absent state.

    Install the Python package and run the complete example from the
    repository root.

    .. code-block:: shell

       python3 bindings/python/examples/estate/observed_object.py

    .. literalinclude:: /examples/observed_object.py
       :language: python

    .. code-block:: text

       versioned_absent -> create
       unknown -> blocked
       complete -> present
       rolled_back -> versioned_absent

    .. rubric:: Related design and guides

    * :doc:`Glossary </glossary>`
    * `Architecture and layer boundaries <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#layers>`_
    * `Estate transaction design <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#estate-transactions>`_
    * `Python manual for estate preview and deployment <../../bindings/python/docs/estate-deployment.html>`_
    * :ref:`estate-rehearse-failed-dns` in the native Python reference.
    """

    #: Match the observation to the authority, kind, and name in the manifest.
    id: ObjectId
    #: The evidence available about the object, such as a known state and revision.
    observation: Observation


@dataclass(frozen=True)
class FixtureWrite:
    """An attempted change in the fixture."""

    object: ObjectId
    restoring: bool
    applied: bool


@dataclass(frozen=True)
class RehearsalResult:
    """The final phase of a transaction, with its writes and observations.

    ``pending`` lists the objects that the rollback did not restore.
    """

    mode: Literal["apply", "rollback", "complete", "rolled_back"]
    failure: str | None
    pending: list[ObjectId]
    writes: list[FixtureWrite]
    observed: list[ObservedObject]


_ReadDiagnosticRecord = TypedDict(
    "_ReadDiagnosticRecord",
    {"id": dict[str, str], "code": str, "message": str, "class": str, "delivery": str},
)


class PreviewStep(TypedDict):
    id: dict[str, str]
    requires: list[dict[str, str]]
    activation: bool
    action: Literal["create", "update", "already_satisfied", "blocked"]
    reason: str | None


class ConnectedPreview(TypedDict):
    steps: list[PreviewStep]
    diagnostics: list[_ReadDiagnosticRecord]


def preview(
    manifest: ManifestInput, *, observed: Sequence[ObservedObject] = ()
) -> list[PreviewStep]:
    """Preview an estate from observations that the caller supplies. Opens no connection."""
    return _request("estate_preview", {
        "manifest": _manifest_input(manifest),
        "observed": [asdict(item) for item in observed],
    })


def secrets(manifest: ManifestInput) -> dict[str, tuple[SecretToken, ...]]:
    """The secrets that the agent of each authority must supply. Opens no connection.

    An authority without secrets is not in the result. Ask each agent for its secrets with
    :meth:`.secrets.SecretAgent.check` before you deploy.
    """
    found = _request("estate_secrets", {"manifest": _manifest_input(manifest)})
    return {authority: tuple(SecretToken(**token) for token in tokens) for authority, tokens in found.items()}


def _identity(data: dict[str, str]) -> ObjectId:
    return ObjectId(data["authority"], data["kind"], data["name"])


def _observation(data: dict) -> Observation:
    return Observation(
        state=ObservationState(data["state"]),
        revision=data.get("revision"),
        owner=data.get("owner"),
        value=data.get("value"),
        restorable=data.get("restorable", False),
    )


@dataclass(frozen=True)
class FixtureBackend:
    """An estate in memory. It can simulate a refusal, a failed verification or a blocked drain."""

    observed: Sequence[ObservedObject] = ()
    reject: ObjectId | None = None
    fail_verification: ObjectId | None = None
    rollback_after_apply: bool = False
    block_drain: bool = False
    #: The secret map of the agent for each authority. The fixture then refuses a secret
    #: that its agent does not supply. If it is None, the fixture accepts each secret.
    agents: Mapping[str, SecretMap] | None = None

    def _input(self, manifest: ManifestInput) -> dict[str, object]:
        return {
            "manifest": _manifest_input(manifest),
            "observed": [asdict(item) for item in self.observed],
            "reject": asdict(self.reject) if self.reject is not None else None,
            "fail_verification": asdict(self.fail_verification) if self.fail_verification is not None else None,
            "rollback_after_apply": self.rollback_after_apply,
            "block_drain": self.block_drain,
            "agents": None if self.agents is None else dict(self.agents),
        }


@dataclass(frozen=True)
class DeploymentBlocker:
    """The reason that blocks a deployment, and its object."""

    id: ObjectId | None
    reason: str


@dataclass(frozen=True)
class DeploymentCheck:
    """The result of a check of the changes and their inverses."""

    ready: bool
    blockers: list[DeploymentBlocker]


def rehearse(
    manifest: ManifestInput,
    *,
    observed: Sequence[ObservedObject] = (),
    reject: ObjectId | None = None,
    fail_verification: ObjectId | None = None,
    rollback_after_apply: bool = False,
    block_drain: bool = False,
    agents: Mapping[str, SecretMap] | None = None,
) -> RehearsalResult:
    """Run apply, verification and rollback in memory. Opens no connection."""
    fixture = FixtureBackend(observed, reject, fail_verification, rollback_after_apply, block_drain, agents)
    return _transaction_result(_request("estate_rehearse", fixture._input(manifest)))


def _transaction_result(result: dict) -> RehearsalResult:
    return RehearsalResult(
        mode=result["mode"],
        failure=result["failure"],
        pending=[_identity(item) for item in result["pending"]],
        writes=[
            FixtureWrite(_identity(item["object"]), item["restoring"], item["applied"])
            for item in result["writes"]
        ],
        observed=[
            ObservedObject(_identity(item["id"]), _observation(item["observation"]))
            for item in result["observed"]
        ],
    )


ConnectedDriver = ArchiveDriver | RestDriver | TmshDriver


def check_deployment(manifest: ManifestInput, target: FixtureBackend) -> DeploymentCheck:
    """Examine the changes and their inverses on a fixture. Changes nothing."""
    result = _request("estate_check_fixture", target._input(manifest))
    return DeploymentCheck(
        result["ready"],
        [
            DeploymentBlocker(_identity(item["id"]) if item["id"] else None, item["reason"])
            for item in result["blockers"]
        ],
    )


def deploy(manifest: ManifestInput, target: FixtureBackend) -> RehearsalResult:
    """Examine a deployment, then run it on a fixture.

    To change devices, use a transaction of :class:`bigip_control.Estate`.
    """
    return _transaction_result(_request("estate_deploy_fixture", target._input(manifest)))


def preview_with_drivers(
    manifest: ManifestInput, *, connections: Mapping[str, ConnectedDriver],
    providers: Providers | None = None,
) -> ConnectedPreview:
    """Read each authority through its driver and preview the estate."""
    request = json.dumps({
        "version": 1,
        "operation": "estate_preview_drivers",
        "input": {"manifest": _manifest_input(manifest)},
    }, default=_encode)
    return cast(ConnectedPreview, _result(json.loads(invoke_drivers(request, dict(connections), providers))))


@dataclass(frozen=True)
class PlannedChange:
    id: ObjectId
    requires: tuple[ObjectId, ...]
    action: Literal["create", "update", "already_satisfied", "blocked"]
    activation: bool
    reason: str | None


@dataclass(frozen=True)
class ReadDiagnostic:
    id: ObjectId
    code: str
    message: str
    classification: str
    delivery: str


@dataclass(frozen=True)
class EstatePreview:
    steps: tuple[PlannedChange, ...]
    diagnostics: tuple[ReadDiagnostic, ...] = ()


@dataclass(frozen=True)
class Estate:
    """A desired topology with its target: a fixture, or the driver of each authority to preview."""

    manifest: ManifestInput
    target: FixtureBackend | Mapping[str, ConnectedDriver]
    providers: Providers | None = field(default=None, kw_only=True, repr=False)

    def preview(self) -> EstatePreview:
        """Read the target and return the planned changes in dependency order."""
        if isinstance(self.target, FixtureBackend):
            steps = preview(self.manifest, observed=self.target.observed)
            diagnostics: list[_ReadDiagnosticRecord] = []
        else:
            projected = preview_with_drivers(self.manifest, connections=self.target, providers=self.providers)
            steps, diagnostics = projected["steps"], projected["diagnostics"]
        return EstatePreview(
            steps=tuple(
                PlannedChange(
                    _identity(step["id"]),
                    tuple(_identity(item) for item in step["requires"]),
                    step["action"], step["activation"], step["reason"],
                )
                for step in steps
            ),
            diagnostics=tuple(
                ReadDiagnostic(_identity(item["id"]), item["code"], item["message"], item["class"], item["delivery"])
                for item in diagnostics
            ),
        )

    def secrets(self) -> dict[str, tuple[SecretToken, ...]]:
        """The secrets that the agent of each authority must supply. See :func:`secrets`."""
        return secrets(self.manifest)

    def _fixture(self) -> FixtureBackend:
        if not isinstance(self.target, FixtureBackend):
            raise TypeError("expected a FixtureBackend. To change devices, use bigip_control.Estate")
        return self.target

    def check(self) -> DeploymentCheck:
        """Examine the changes and their inverses on the fixture. Changes nothing."""
        return check_deployment(self.manifest, self._fixture())

    def deploy(self) -> RehearsalResult:
        """Run the deployment on the fixture. See :func:`deploy`."""
        return deploy(self.manifest, self._fixture())
