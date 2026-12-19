# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The control of BIG-IP devices: ``Adaptor.open``, then ``adaptor.device(authority)``.

``AsyncAdaptor`` is the async form for asyncio, with the same methods.

Every verb for one device is on the device, and ``device.transaction()`` is the one write path.
``Estate(adaptor).transaction(release, stage)`` is the one surface for more than one device.
"""

import json

from bigip_control.secret import _encode
from bigip_control._native import (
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
from bigip_control._native import (
    Adaptor,
    ArchiveDriver,
    AsyncAdaptor,
    AsyncDevice,
    AsyncOutcome,
    AsyncPrepared,
    AsyncRun,
    AsyncTransaction,
    Claim,
    CommitOutcome,
    Cohort,
    Connection,
    Device,
    Estate,
    EstateStatus,
    EstateTransaction,
    FieldState,
    Key,
    Observation,
    Pending,
    Place,
    Prepared,
    PreparedEstate,
    Preview,
    Providers,
    RestDriver,
    Run,
    RunStatus,
    ServingPath,
    SourceDifference,
    Stage,
    Transaction,
    TmshDriver,
    TmuiDriver,
    TrafficPlan,
    View,
    pool,
)
from bigip_control.errors import (
    BigipError,
    ConflictError,
    InDoubtError,
    InvalidError,
    LostRaceError,
    NotFoundError,
    PartialError,
    RefusedError,
    StaleError,
    UnavailableError,
    UnsupportedError,
)


def invoke(operation: str, input_data: object) -> dict[str, object]:
    """Run one version 1 request. The envelope has ``version`` and one of ``result`` or ``error``."""
    return json.loads(
        invoke_json(
            json.dumps({"version": 1, "operation": operation, "input": input_data}, default=_encode)
        )
    )


__all__ = [
    "Adaptor",
    "ArchiveDriver",
    "AsyncAdaptor",
    "AsyncDevice",
    "AsyncOutcome",
    "AsyncPrepared",
    "AsyncRun",
    "AsyncTransaction",
    "Claim",
    "CommitOutcome",
    "Cohort",
    "Connection",
    "BigipError",
    "ConflictError",
    "Device",
    "Estate",
    "EstateStatus",
    "EstateTransaction",
    "FieldState",
    "InDoubtError",
    "InvalidError",
    "Key",
    "LostRaceError",
    "NotFoundError",
    "Observation",
    "PartialError",
    "Pending",
    "Place",
    "Prepared",
    "PreparedEstate",
    "Preview",
    "Providers",
    "RefusedError",
    "RestDriver",
    "Run",
    "RunStatus",
    "ServingPath",
    "SourceDifference",
    "Stage",
    "StaleError",
    "TmshDriver",
    "TmuiDriver",
    "Transaction",
    "TrafficPlan",
    "UnavailableError",
    "UnsupportedError",
    "View",
    "pool",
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
