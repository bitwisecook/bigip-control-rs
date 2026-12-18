# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Previews, checks and fixture transactions for an estate."""

from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass, fields
from ipaddress import IPv4Address, IPv4Network, IPv6Address, IPv6Network
from os import fspath
from typing import Literal, TypedDict, cast

from bigip_control import Endpoint
from bigip_control import transport
from bigip_control._protocol import request as _request
from bigip_control.adaptor import ManagedObject, MonitorPolicy, ObjectId, Observation, ObservationState
from bigip_control.secret import SecretMap, SecretToken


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
    pool: str | ObjectId | ManagedObject | None = None
    rules: Sequence[str | ObjectId | ManagedObject] | None = None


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
    if isinstance(value, ManagedObject):
        return value.path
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


@dataclass(frozen=True)
class ObservedObject:
    """An object and its observation before or after a fixture transaction."""

    id: ObjectId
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


ReadDiagnostic = TypedDict(
    "ReadDiagnostic",
    {"id": dict[str, str], "message": str, "class": str | None, "delivery": str | None},
)


class PreviewStep(TypedDict):
    id: dict[str, str]
    requires: list[dict[str, str]]
    activation: bool
    action: Literal["create", "update", "already_satisfied", "blocked"]
    reason: str | None


class ConnectedPreview(TypedDict):
    steps: list[PreviewStep]
    diagnostics: list[ReadDiagnostic]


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


def _driver(driver: transport.Driver) -> dict[str, object]:
    if isinstance(driver, (transport.SCF, transport.UCS, transport.QKView)):
        return {
            "kind": "archive",
            "format": type(driver).__name__.lower(),
            "path": fspath(driver.path),
            "passphrase": driver.passphrase if isinstance(driver, transport.UCS) else None,
        }
    tmsh = isinstance(driver, transport.TMSH)
    connection = driver.connection if isinstance(driver, transport.TMSH) else driver
    if isinstance(connection, transport.SSH):
        return {
            "kind": "ssh", "host": connection.host, "port": connection.port,
            "username": connection.username, "password": connection.password,
            "known_hosts": fspath(connection.known_hosts),
        }
    if isinstance(connection, transport.IControlRest):
        return {
            "kind": "rest", "host": connection.host, "port": connection.port,
            "username": connection.username, "password": connection.password,
            "verify_tls": connection.verify_tls, "timeout_seconds": connection.timeout,
            "tmsh": tmsh,
        }
    raise TypeError("expected an iControl REST, tmsh or archive driver")


def _connected_input(
    manifest: ManifestInput, connections: Mapping[str, transport.Driver]
) -> dict[str, object]:
    return {
        "manifest": _manifest_input(manifest),
        "drivers": {authority: _driver(driver) for authority, driver in connections.items()},
    }


def check_deployment(
    manifest: ManifestInput, target: FixtureBackend | Mapping[str, transport.Driver]
) -> DeploymentCheck:
    """Examine the changes and their inverses on a fixture or on devices. Changes nothing."""
    if isinstance(target, FixtureBackend):
        result = _request("estate_check_fixture", target._input(manifest))
    else:
        result = _request("estate_check_deployment", _connected_input(manifest, target))
    return DeploymentCheck(
        result["ready"],
        [
            DeploymentBlocker(_identity(item["id"]) if item["id"] else None, item["reason"])
            for item in result["blockers"]
        ],
    )


def deploy(
    manifest: ManifestInput, target: FixtureBackend | Mapping[str, transport.Driver]
) -> RehearsalResult:
    """Examine a deployment, then run it.

    No driver supplies a qualified write. Thus a target of drivers always raises
    :class:`~bigip_control.adaptor.DriverError`, and only a fixture can change.
    """
    if isinstance(target, FixtureBackend):
        result = _request("estate_deploy_fixture", target._input(manifest))
    else:
        result = _request("estate_deploy", _connected_input(manifest, target))
    return _transaction_result(result)


def preview_with_drivers(
    manifest: ManifestInput, *, connections: Mapping[str, transport.Driver]
) -> ConnectedPreview:
    """Read each authority through its driver and preview the estate."""
    return cast(ConnectedPreview, _request(
        "estate_preview_drivers",
        _connected_input(manifest, connections),
    ))


@dataclass(frozen=True)
class PlannedChange:
    id: ObjectId
    requires: tuple[ObjectId, ...]
    action: Literal["create", "update", "already_satisfied", "blocked"]
    activation: bool
    reason: str | None


@dataclass(frozen=True)
class ReadFailure:
    id: ObjectId
    message: str
    classification: str | None
    delivery: str | None


@dataclass(frozen=True)
class EstatePreview:
    steps: tuple[PlannedChange, ...]
    diagnostics: tuple[ReadFailure, ...] = ()


@dataclass(frozen=True)
class Estate:
    """A desired topology with its deployment target."""

    manifest: ManifestInput
    target: FixtureBackend | Mapping[str, transport.Driver]

    def preview(self) -> EstatePreview:
        """Read the target and return the planned changes in dependency order."""
        if isinstance(self.target, FixtureBackend):
            steps = preview(self.manifest, observed=self.target.observed)
            diagnostics: list[ReadDiagnostic] = []
        else:
            projected = preview_with_drivers(self.manifest, connections=self.target)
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
                ReadFailure(_identity(item["id"]), item["message"], item["class"], item["delivery"])
                for item in diagnostics
            ),
        )

    def secrets(self) -> dict[str, tuple[SecretToken, ...]]:
        """The secrets that the agent of each authority must supply. See :func:`secrets`."""
        return secrets(self.manifest)

    def check(self) -> DeploymentCheck:
        """Examine the changes and their inverses. Changes nothing."""
        return check_deployment(self.manifest, self.target)

    def deploy(self) -> RehearsalResult:
        """Read the target again, then run the deployment. See :func:`deploy`."""
        return deploy(self.manifest, self.target)


class _RESTOriginalBody(TypedDict, total=False):
    body_base64: str


class RESTResponse(_RESTOriginalBody):
    status: int
    headers: list[list[str]]
    encoding: Literal["json", "text", "base64"]
    body: object


def inspect_rest(
    driver: transport.IControlRest,
    method: Literal["GET", "HEAD", "OPTIONS"],
    route: str,
    *,
    parameters: Sequence[str] = (),
    query: Mapping[str, str] | None = None,
) -> RESTResponse:
    """Read one route of the v21 catalogue and return the native response.

    ``parameters`` are the values for the route template, in order.
    """
    return cast(RESTResponse, _request("rest_inspect", {
        "driver": _driver(driver),
        "method": method,
        "route": route,
        "parameters": list(parameters),
        "query": dict(query or {}),
    }))
