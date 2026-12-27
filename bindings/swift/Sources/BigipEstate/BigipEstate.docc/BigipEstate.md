# ``BigipEstate``

Compare an estate manifest with observations from its configured drivers.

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

## Topics

### Compare observed state

- ``Estate``
- ``EstatePreview``
