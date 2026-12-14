# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read-only BIG-IP graph views and an offline rollout fixture."""

import json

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
    """Execute a version 1 offline request and return its response envelope."""
    return json.loads(
        invoke_json(
            json.dumps({"version": 1, "operation": operation, "input": input_data})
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
