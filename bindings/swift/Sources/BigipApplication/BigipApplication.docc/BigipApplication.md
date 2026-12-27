# ``BigipApplication``

Calculate a proposed release from an application document.

## Overview

Create a ``ReleasePlan`` from JSON before you connect to an estate. The planner
orders the steps by their dependencies. Each stage lists the traffic targets
and their shares before and after the proposed change. A share of 10,000 basis
points is all traffic. The final stage promotes the new revision.

```swift
import BigipApplication
import Foundation

let document = try Data(contentsOf: URL(fileURLWithPath: "checkout-two-site-release.json"))
let plan = try ReleasePlan(document: Array(document))
for stage in plan.stages {
    print(stage.number, stage.estateRevision, stage.promotion)
}
```

Use the release fixture to read a canary stage and a final promotion. See the
[application guide](https://bitwisecook.github.io/bigip-control-rs/docs/guides/application.html)
for the document structure. The
[deployment diagram](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate-deployment.html)
shows where the release plan is used. Import `BigipEstate` when you need
driver observations.

## Topics

### Plan a release

- ``ReleasePlan``
- ``PlannedObject``
