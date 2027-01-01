# ``BigipEstate``

Compare an estate manifest or coordinate a stage across checked device drafts.

## Overview

Create an ``Estate`` with the manifest JSON. Give each authority one driver.
Await ``Estate/preview(drivers:providers:)`` to run a read-only comparison.
The inputs can include saved configuration and a connected device.

The result gives steps in dependency order. A failed read appears in
``EstatePreview/diagnostics`` with its classification and delivery. A blocked
step carries the explanation that the preview gives. The driver read cannot
prove ownership or absence on this path.

If a task is cancelled, Swift ends its wait. Reads that started can still
finish. The preview does not apply the proposed changes or open a run.

[Define an estate](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate.html) ·
[See the deployment sequence](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate-deployment.html) ·
[Read the glossary](https://bitwisecook.github.io/bigip-control-rs/docs/glossary.html)

## Find workload associations

Open a ``CheckedEstate`` over the adaptor and call
``CheckedEstate/workloadAssociations(_:resolver:)`` to look up device objects
for a workload or workloads for an authority-qualified object. A part key
retains its parent.

```swift
let workload = WorkloadAssociations.WorkloadID(provider: "registry", name: "checkout")
let pool = try adaptor.device("east").key(kind: "ltm/pool", path: "/Tenant/checkout")
let object = WorkloadAssociations.ObjectID(authority: "east", key: pool)
let row = WorkloadAssociations.Match(workload: workload, object: object)
let evidence = WorkloadAssociations.Source(source: "registry", revision: "r7", associations: [row])
let estate = try CheckedEstate(adaptor: adaptor)
let report = try await estate.workloadAssociations(.workload(workload)) { _ in [evidence] }
```

For the reverse lookup, pass `.object(object)` and return only matches for
that object. The resolver supplies separate evidence for each source. Set
`partialReason` for incomplete coverage and `ambiguity` for a candidate
relationship. An empty array indicates no source coverage.

The resolver can suspend and should give its own I/O a deadline. Task
cancellation retires the native answer and requests cancellation of the
resolver. A resolver error is available through
``WorkloadAssociations/ResolverFailure``. The report grants no write authority.

## Stage device drafts

Open an adaptor with a directory journal for work that must survive a process
restart. Pass it to ``CheckedEstate/init(adaptor:)``. The estate uses the same
drivers and journal as the adaptor. Use ``CheckedEstate/init(adaptor:servingPaths:)``
to declare an existing DNS wide IP and its two cohorts.

Create the draft synchronously. Copy each participant's unsubmitted device
draft with ``EstateStage/use(_:)``. Save ``EstateStage/id`` before awaiting
``EstateStage/prepare()``. Preparation can contact devices and stops before
the durable decision to commit. Await ``PreparedEstateStage/stop()`` to stop
there, or ``PreparedEstateStage/commit()`` to record the decision and switch
the participants. Both operations consume the native prepared state when
started.

Wait cancellation can leave native work running. With the earlier
coordinator stopped, reopen the same drivers and journal. Await
``CheckedEstate/status(_:)`` to read the decision and the participant phases
without contacting a device. Await ``CheckedEstate/recover()`` to continue
unfinished stages. Recovery can contact devices and complete a decided
switch. Dropping the Swift handles does not remove a stage from the journal.

[Rehearse an estate stage in Swift](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/getting-started.html#checked-estate-stage)
· [Review the durable decision](https://bitwisecook.github.io/bigip-control-rs/docs/design/execution-timelines.html#admit-and-commit)

## Review DNS and group evidence

Declare each ``ServingPath`` with its DNS authority, wide IP, two pools and
virtual servers. Declaring the paths does no device I/O. Await
``EstateStage/cohorts()`` to read which cohort is live. Its order can differ
from the declaration. This read does not reserve the traffic path.

For ConfigSync, stage one writer. Bind the prior revision and the full peer
references with ``EstateStage/declareSyncGroup(writer:baseline:trafficGroup:acceptReceivingSave:)``.
Accept a possible receiving save only with approval. Await
``EstateStage/previewSyncGroups()`` to review the current peer evidence. The
preview reads the peers and does not send a push.

[Rehearse the Swift evidence read](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/getting-started.html#read-serving-cohorts)
· [Review estate deployment](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate-deployment.html)

## Topics

### Compare observed state

- ``Estate``
- ``EstatePreview``

### Find workload associations

- ``CheckedEstate/workloadAssociations(_:resolver:)``
- ``WorkloadAssociations``

### Stage checked changes

- ``CheckedEstate``
- ``EstateStage``
- ``PreparedEstateStage``
- ``EstateStageStatus``
- ``EstateStageOutcome``

### Review DNS and group evidence

- ``ServingPath``
- ``ServingCohorts``
- ``ConfigSyncBaseline``
