# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The control of BIG-IP devices: ``Adaptor.open``, then ``adaptor.device(authority)``.

``AsyncAdaptor`` is the async form for asyncio, with the same methods.

Every verb for one device is on the device, and ``device.transaction()`` is the one write path.
``Estate(adaptor).transaction(release, stage)`` is the one surface for more than one device.
"""

import json

from bigip_control import _abi as _abi
from bigip_control.secret import _encode
from bigip_control._native import (
    Endpoint,
    invoke_json,
)
from bigip_control._native import (
    Access,
    Allocations,
    AsyncEstate,
    ArchiveDriver,
    BaselineReadiness,
    LicenseStatus,
    ObjectStatus,
    Claim,
    Cohort,
    Connection,
    DeviceIdentity,
    Estate,
    EstateDefinition,
    EstateSnapshot,
    EstateStatus,
    EstateTransaction,
    PersistenceCount,
    PersistenceQuery,
    Place,
    PreparedEstate,
    RestDriver,
    ServingPath,
    Stage,
    TmctlDriver,
    Statistics,
    StatisticSample,
    UnjoinedStatisticRow,
    RefusedStatistic,
    TmshDriver,
    TmuiDriver,
    TrafficPlan,
    names_for_placement,
    pool,
)
from bigip_control.adaptor import (
    Adaptor,
    AsyncAdaptor,
    AsyncDevice,
    AsyncOutcome,
    AsyncPrepared,
    AsyncRun,
    AsyncTransaction,
    CommitOutcome,
    Device,
    FastApplication,
    FieldState,
    Key,
    ObjectClassification,
    Observation,
    Pending,
    Prepared,
    Preview,
    Providers,
    Run,
    RunStatus,
    EncryptedUCSReceipt,
    EncryptedUCSRequest,
    SourceDifference,
    TemporaryFile,
    TenantChange,
    TenantReview,
    Transaction,
    View,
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
    "TenantReview",
    "TenantChange",
    "TemporaryFile",
    "FastApplication",
    "Access",
    "Adaptor",
    "Allocations",
    "ArchiveDriver",
    "AsyncAdaptor",
    "AsyncDevice",
    "AsyncEstate",
    "AsyncOutcome",
    "AsyncPrepared",
    "AsyncRun",
    "AsyncTransaction",
    "BaselineReadiness",
    "LicenseStatus",
    "ObjectStatus",
    "Claim",
    "CommitOutcome",
    "Cohort",
    "Connection",
    "BigipError",
    "ConflictError",
    "Device",
    "DeviceIdentity",
    "Estate",
    "EstateDefinition",
    "EstateSnapshot",
    "EstateStatus",
    "EstateTransaction",
    "FieldState",
    "InDoubtError",
    "InvalidError",
    "Key",
    "LostRaceError",
    "NotFoundError",
    "ObjectClassification",
    "Observation",
    "PartialError",
    "Pending",
    "PersistenceCount",
    "PersistenceQuery",
    "Place",
    "Prepared",
    "PreparedEstate",
    "Preview",
    "Providers",
    "RefusedError",
    "RestDriver",
    "Run",
    "RunStatus",
    "EncryptedUCSReceipt",
    "EncryptedUCSRequest",
    "ServingPath",
    "SourceDifference",
    "Stage",
    "StaleError",
    "TmctlDriver",
    "Statistics",
    "StatisticSample",
    "UnjoinedStatisticRow",
    "RefusedStatistic",
    "TmshDriver",
    "TmuiDriver",
    "Transaction",
    "TrafficPlan",
    "UnavailableError",
    "UnsupportedError",
    "View",
    "names_for_placement",
    "pool",
    "Endpoint",
    "invoke",
]
