# SPDX-License-Identifier: MIT

"""Plan blue/green and canary application releases."""

import json
from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass

from bigip_control import FixtureRollout
from bigip_control._protocol import request
from bigip_control.adaptor import ObjectId
from bigip_control.estate import ManifestInput, _identity, _manifest_input


@dataclass(frozen=True)
class WeightedTarget:
    target: ObjectId
    basis_points: int


@dataclass(frozen=True)
class TrafficAllocation:
    ingress: ObjectId
    before: tuple[WeightedTarget, ...]
    after: tuple[WeightedTarget, ...]


@dataclass(frozen=True)
class StageStep:
    id: ObjectId
    requires: tuple[ObjectId, ...]
    activation: bool


@dataclass(frozen=True)
class ReleaseStage:
    number: int
    promotion: bool
    estate_revision: str
    allocations: Mapping[str, TrafficAllocation]
    steps: tuple[StageStep, ...]


@dataclass(frozen=True)
class ReleasePlan:
    application: str
    blue_revision: str
    green_revision: str
    stages: tuple[ReleaseStage, ...]


@dataclass(frozen=True)
class Ingress:
    listener: ObjectId
    blue: ObjectId
    green: ObjectId


@dataclass(frozen=True)
class BlueGreen:
    """A direct promotion from blue to green."""


@dataclass(frozen=True)
class Canary:
    """Green allocation in basis points for each ingress at each stage."""

    stages: Sequence[Mapping[str, int]]


@dataclass(frozen=True)
class Release:
    topology: ManifestInput
    blue_revision: str
    green_revision: str
    ingress: Mapping[str, Ingress]
    rollout: BlueGreen | Canary = BlueGreen()


def _release_input(release: Release | Mapping[str, object]) -> dict[str, object]:
    if isinstance(release, Release):
        strategy = release.rollout
        rollout = (
            {"strategy": "canary", "stages": [dict(stage) for stage in strategy.stages]}
            if isinstance(strategy, Canary)
            else {"strategy": "blue_green"}
        )
        return {
            "topology": _manifest_input(release.topology),
            "blue_revision": release.blue_revision,
            "green_revision": release.green_revision,
            "ingress": {name: asdict(ingress) for name, ingress in release.ingress.items()},
            "rollout": rollout,
        }
    return dict(release)


def rehearse(release: Release) -> FixtureRollout:
    """Open a fixture in memory with all traffic on blue."""
    return FixtureRollout.from_json(json.dumps(_release_input(release)))


def plan(release: Release | Mapping[str, object]) -> ReleasePlan:
    """Validate a release and return its stages in order."""
    payload = _release_input(release)
    result = request("application_plan", payload)
    return ReleasePlan(
        result["application"], result["blue_revision"], result["green_revision"],
        tuple(
            ReleaseStage(
                stage["stage"], stage["promotion"], stage["estate_revision"],
                {site: _allocation(value) for site, value in stage["allocations"].items()},
                tuple(
                    StageStep(
                        _identity(step["id"]),
                        tuple(_identity(item) for item in step["requires"]),
                        step["activation"],
                    )
                    for step in stage["steps"]
                ),
            )
            for stage in result["stages"]
        ),
    )


def _allocation(value: dict) -> TrafficAllocation:
    def weights(targets: list[dict]) -> tuple[WeightedTarget, ...]:
        return tuple(WeightedTarget(_identity(item["target"]), item["basis_points"]) for item in targets)

    return TrafficAllocation(_identity(value["ingress"]), weights(value["before"]), weights(value["after"]))
