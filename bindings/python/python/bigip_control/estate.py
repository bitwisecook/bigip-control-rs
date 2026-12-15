# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Estate previews, deployment preflight and fixture transactions."""

from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass, fields
from ipaddress import IPv4Address, IPv4Network, IPv6Address, IPv6Network
from os import fspath
from typing import Literal, TypedDict, cast

from . import Endpoint, drivers
from ._protocol import request as _request
from .adaptor import ManagedObject, MonitorPolicy, ObjectId, ObjectKind, Observation, ObservationState


@dataclass(frozen=True)
class Authority:
    kind: Literal["ltm", "dns", "waf", "firewall"]
    writer: str
    members: Sequence[str]


@dataclass(frozen=True)
class Site:
    name: str
    listener: ObjectId
    dns_member: ObjectId


@dataclass(frozen=True, kw_only=True)
class PoolMemberSpec:
    """A desired pool endpoint with an optional configured member name."""

    address: Endpoint
    name: str | None = None


@dataclass(frozen=True, kw_only=True)
class PoolConfiguration:
    """Desired LTM members and optional monitor policy."""

    members: Sequence[Endpoint | PoolMemberSpec]
    monitor_policy: MonitorPolicy | None = None


@dataclass(frozen=True, kw_only=True)
class ListenerConfiguration:
    """A desired listener destination and optional linked objects."""

    destination: Endpoint
    pool: str | ObjectId | ManagedObject | None = None
    rules: Sequence[str | ObjectId | ManagedObject] | None = None


@dataclass(frozen=True, kw_only=True)
class MonitorConfiguration:
    """TCP monitor interval and timeout in seconds."""

    interval: int
    timeout: int


@dataclass(frozen=True, kw_only=True)
class DNSConfiguration:
    """A DNS pool or Wide IP's record type."""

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
        supported = {
            PoolConfiguration: (ObjectKind.POOL,),
            ListenerConfiguration: (ObjectKind.VIRTUAL, ObjectKind.DNS_SERVER_VIRTUAL),
            MonitorConfiguration: (ObjectKind.MONITOR,),
            DNSConfiguration: (ObjectKind.DNS_POOL, ObjectKind.WIDE_IP),
            RuleConfiguration: (ObjectKind.RULE,),
        }
        if not isinstance(self.desired, Mapping) and self.id.kind not in supported.get(type(self.desired), ()):
            raise ValueError(f"{type(self.desired).__name__} does not describe {self.id.kind.value}")


@dataclass(frozen=True)
class Manifest:
    """A desired estate topology built with Python object identities and values."""

    application: str
    revision: str
    authorities: Mapping[str, Authority]
    sites: Sequence[Site]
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
    """An object and its initial or final fixture observation."""

    id: ObjectId
    observation: Observation


@dataclass(frozen=True)
class FixtureWrite:
    """An attempted change within the isolated fixture."""

    object: ObjectId
    restoring: bool
    applied: bool


@dataclass(frozen=True)
class RehearsalResult:
    """The final transaction phase, write trace and observations."""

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
    """Preview an estate using explicit fixture observations."""
    return _request("estate_preview", {
        "manifest": _manifest_input(manifest),
        "observed": [asdict(item) for item in observed],
    })


def _identity(data: dict[str, str]) -> ObjectId:
    return ObjectId(data["authority"], data["partition"], ObjectKind(data["kind"]), data["name"])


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
    """An isolated estate and optional failure injection for a deployment."""

    observed: Sequence[ObservedObject] = ()
    reject: ObjectId | None = None
    fail_verification: ObjectId | None = None
    rollback_after_apply: bool = False
    block_drain: bool = False

    def _input(self, manifest: ManifestInput) -> dict[str, object]:
        return {
            "manifest": _manifest_input(manifest),
            "observed": [asdict(item) for item in self.observed],
            "reject": asdict(self.reject) if self.reject is not None else None,
            "fail_verification": asdict(self.fail_verification) if self.fail_verification is not None else None,
            "rollback_after_apply": self.rollback_after_apply,
            "block_drain": self.block_drain,
        }


@dataclass(frozen=True)
class DeploymentBlocker:
    """A failed qualification and its affected object."""

    id: ObjectId | None
    reason: str


@dataclass(frozen=True)
class DeploymentCheck:
    """The result of checking forward changes and inverses."""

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
) -> RehearsalResult:
    """Exercise apply, verification and rollback without opening a connection."""
    fixture = FixtureBackend(observed, reject, fail_verification, rollback_after_apply, block_drain)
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


def _driver(driver: drivers.Driver) -> dict[str, object]:
    if isinstance(driver, (drivers.SCF, drivers.UCS, drivers.QKView)):
        return {
            "kind": "archive",
            "format": type(driver).__name__.lower(),
            "path": fspath(driver.path),
            "passphrase": driver.passphrase if isinstance(driver, drivers.UCS) else None,
        }
    tmsh = isinstance(driver, drivers.TMSH)
    connection = driver.connection if isinstance(driver, drivers.TMSH) else driver
    if isinstance(connection, drivers.SSH):
        return {
            "kind": "ssh", "host": connection.host, "port": connection.port,
            "username": connection.username, "password": connection.password,
            "known_hosts": fspath(connection.known_hosts),
        }
    if isinstance(connection, drivers.IControlRest):
        return {
            "kind": "rest", "host": connection.host, "port": connection.port,
            "username": connection.username, "password": connection.password,
            "verify_tls": connection.verify_tls, "timeout_seconds": connection.timeout,
            "tmsh": tmsh,
        }
    raise TypeError("expected an iControl REST, tmsh or archive driver")


def _connected_input(
    manifest: ManifestInput, connections: Mapping[str, drivers.Driver]
) -> dict[str, object]:
    return {
        "manifest": _manifest_input(manifest),
        "drivers": {authority: _driver(driver) for authority, driver in connections.items()},
    }


def check_deployment(
    manifest: ManifestInput, target: FixtureBackend | Mapping[str, drivers.Driver]
) -> DeploymentCheck:
    """Preflight a fixture or the designated writers without applying changes."""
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
    manifest: ManifestInput, target: FixtureBackend | Mapping[str, drivers.Driver]
) -> RehearsalResult:
    """Run a checked deployment. Connected changes without qualified writes raise DriverError."""
    if isinstance(target, FixtureBackend):
        result = _request("estate_deploy_fixture", target._input(manifest))
    else:
        result = _request("estate_deploy", _connected_input(manifest, target))
    return _transaction_result(result)


def preview_with_drivers(
    manifest: ManifestInput, *, connections: Mapping[str, drivers.Driver]
) -> ConnectedPreview:
    """Read each authority through its configured driver and preview the estate."""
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
    """A desired topology bound to one deployment target."""

    manifest: ManifestInput
    target: FixtureBackend | Mapping[str, drivers.Driver]

    def preview(self) -> EstatePreview:
        """Observe the bound authorities and expose the plan as Python objects."""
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

    def check(self) -> DeploymentCheck:
        """Check the deployment and its required inverse operations."""
        return check_deployment(self.manifest, self.target)

    def deploy(self) -> RehearsalResult:
        """Execute through the bound target after rechecking its baselines."""
        return deploy(self.manifest, self.target)


class _RESTOriginalBody(TypedDict, total=False):
    body_base64: str


class RESTResponse(_RESTOriginalBody):
    status: int
    headers: list[list[str]]
    encoding: Literal["json", "text", "base64"]
    body: object


def inspect_rest(
    driver: drivers.IControlRest,
    method: Literal["GET", "HEAD", "OPTIONS"],
    route: str,
    *,
    parameters: Sequence[str] = (),
    query: Mapping[str, str] | None = None,
) -> RESTResponse:
    """Read a catalogued route and retain its native response."""
    return cast(RESTResponse, _request("rest_inspect", {
        "driver": _driver(driver),
        "method": method,
        "route": route,
        "parameters": list(parameters),
        "query": dict(query or {}),
    }))
