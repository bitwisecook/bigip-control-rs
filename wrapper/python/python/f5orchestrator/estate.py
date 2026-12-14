# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read-only previews and isolated rehearsals of estate transactions."""

from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass
from os import fspath
from typing import Literal, TypedDict, cast

from . import drivers, invoke
from .adaptor import DriverError, ObjectId, ObjectKind, Observation, ObservationState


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


def _request(operation: str, payload: dict[str, object]) -> dict:
    response = invoke(operation, payload)
    if "error" in response:
        error = cast(dict[str, str], response["error"])
        raise DriverError(error["message"], error["code"], None)
    return cast(dict, response["result"])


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


def rehearse(
    manifest: Mapping[str, object],
    *,
    observed: Sequence[ObservedObject] = (),
    reject: ObjectId | None = None,
    fail_verification: ObjectId | None = None,
    rollback_after_apply: bool = False,
    block_drain: bool = False,
) -> RehearsalResult:
    """Exercise apply, verification and rollback without opening a connection."""
    result = _request(
        "estate_rehearse",
        {
            "manifest": dict(manifest),
            "observed": [asdict(item) for item in observed],
            "reject": asdict(reject) if reject is not None else None,
            "fail_verification": asdict(fail_verification) if fail_verification is not None else None,
            "rollback_after_apply": rollback_after_apply,
            "block_drain": block_drain,
        },
    )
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


def preview_with_drivers(
    manifest: Mapping[str, object], *, connections: Mapping[str, drivers.Driver]
) -> ConnectedPreview:
    """Read each authority through its configured driver and preview the estate."""
    return cast(ConnectedPreview, _request(
        "estate_preview_drivers",
        {
            "manifest": dict(manifest),
            "drivers": {authority: _driver(driver) for authority, driver in connections.items()},
        },
    ))


class RESTResponse(TypedDict):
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
