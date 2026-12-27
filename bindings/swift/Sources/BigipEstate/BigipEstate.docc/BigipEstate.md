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

## Stage device drafts

Open an adaptor with a directory journal for work that must survive a process
restart. Pass it to ``CheckedEstate/init(adaptor:)``. The estate uses the same
drivers and journal as the adaptor. This path stages device drafts without a
configured DNS traffic switch.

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

## Topics

### Compare observed state

- ``Estate``
- ``EstatePreview``

### Stage checked changes

- ``CheckedEstate``
- ``EstateStage``
- ``PreparedEstateStage``
- ``EstateStageStatus``
- ``EstateStageOutcome``
