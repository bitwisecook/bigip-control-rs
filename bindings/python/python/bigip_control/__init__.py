# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read-only graph views of BIG-IP snapshots, and a rollout fixture in memory."""

import json

from .secrets import _encode
from ._native import (
    Endpoint,
    FixtureRollout,
    Graph,
    GraphObject,
    ManagedObjectId,
    Pool,
    PoolLink,
    PoolMember,
    PoolMonitorMode,
    PoolMonitorPolicy,
    RolloutMode,
    RolloutOutcome,
    TrafficWeights,
    UnresolvedReferenceError,
    VirtualServer,
    WriteReceipt,
    invoke_json,
)


def invoke(operation: str, input_data: object) -> dict[str, object]:
    """Run one version 1 request. The envelope has ``version`` and one of ``result`` or ``error``."""
    return json.loads(
        invoke_json(
            json.dumps({"version": 1, "operation": operation, "input": input_data}, default=_encode)
        )
    )


__all__ = [
    "Endpoint",
    "FixtureRollout",
    "Graph",
    "GraphObject",
    "ManagedObjectId",
    "Pool",
    "PoolLink",
    "PoolMember",
    "PoolMonitorMode",
    "PoolMonitorPolicy",
    "RolloutMode",
    "RolloutOutcome",
    "TrafficWeights",
    "UnresolvedReferenceError",
    "VirtualServer",
    "WriteReceipt",
    "invoke",
]
