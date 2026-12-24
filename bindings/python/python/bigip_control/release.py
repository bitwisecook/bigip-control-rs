# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Move traffic from a blue revision to a green one, with a strategy and a control of the program.

A strategy gives the stages, and does not know a device. ``traffic_stages`` checks them. A
``TrafficControl`` makes one share on one device. ``EstateTransaction.use_traffic_stage`` uses
both in a stage of an estate.

A share is the part of the traffic that green has, in basis points: 10000 is all.
"""

from __future__ import annotations

from collections.abc import Callable, Collection, Mapping, Sequence
from typing import TYPE_CHECKING, Any, NotRequired, Protocol, TypedDict

from bigip_control import _native
from bigip_control.application import BlueGreen, Canary

if TYPE_CHECKING:
    import bigip_control

#: All the traffic.
FULL = 10_000


class Scope(TypedDict):
    """A place where traffic can move, such as a site.

    ``green`` is the verified share now. ``granularity`` is the smallest change that the control
    can make. ``excluded`` says why traffic cannot move here, such as DNS that gives one address
    for the two revisions.
    """

    green: NotRequired[int]
    granularity: NotRequired[int]
    excluded: NotRequired[str]
    labels: NotRequired[dict[str, str]]


class ReleaseView(TypedDict):
    """What a strategy knows."""

    application: str
    blue_revision: str
    green_revision: str
    scopes: dict[str, Scope]


class StageIntent(TypedDict):
    """What one stage must do. A scope that it omits keeps its share."""

    name: str
    green: Mapping[str, int]


class Share(TypedDict):
    before: int
    after: int


class TrafficStage(TypedDict):
    """A checked stage. After a ``promotion``, green has all the traffic."""

    number: int
    name: str
    promotion: bool
    shares: dict[str, Share]


class ReleaseRecord(TypedDict):
    """The stage of a release in the journal, with the version of its control."""

    number: int
    control: str
    shares: dict[str, Share]


#: The devices that move the traffic of each scope. All of them change in one stage.
TrafficScopes = Mapping[str, Collection[str]]
#: A built-in strategy, the stages of another planner, or a function that gives the stages.
Strategy = BlueGreen | Canary | Sequence[StageIntent] | Callable[[ReleaseView], Sequence[StageIntent]]


class TrafficControl(Protocol):
    """How traffic moves on a device, such as a ratio or an entry of a data group.

    No method does I/O. The estate reads and writes the devices, and refuses an edit of an
    object that ``resources`` does not name.
    """

    version: str

    def resources(self, scope: str, authority: str, /) -> list[bigip_control.Key]: ...
    def edit(self, scope: str, authority: str, green: int, tx: bigip_control.Transaction, /) -> None:
        """Edits the draft, so that green gets its share."""
        ...

    def share(self, scope: str, authority: str, found: list[bigip_control.Observation], /) -> int | None:
        """The share of green in what the device has, or ``None`` if that is not clear."""
        ...


def traffic_stages(view: ReleaseView, strategy: Strategy) -> list[TrafficStage]:
    """Get the stages of a release from a strategy, and check each one. No I/O."""
    options: dict[str, Any]
    if isinstance(strategy, BlueGreen):
        options = {"rollout": {"strategy": "blue_green"}}
    elif isinstance(strategy, Canary):
        options = {"rollout": {"strategy": "canary", "stages": strategy.stages}}
    else:
        options = {"intents": strategy(view) if callable(strategy) else strategy}
    stages: list[TrafficStage] = _native.traffic_stages(view, **options)
    return stages


__all__ = [
    "FULL",
    "ReleaseRecord",
    "ReleaseView",
    "Scope",
    "Share",
    "StageIntent",
    "Strategy",
    "TrafficControl",
    "TrafficScopes",
    "TrafficStage",
    "traffic_stages",
]
