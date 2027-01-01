# ApplicationPlan

[TypeScript manual](../../../typescript.md#api-reference)
· [Binding protocol](../protocol.md#application_plan)
· [Type declaration](../../../protocol/index.mts)

An `ApplicationPlan` is the wire result of planning a
[release](../../../../../docs/glossary.rst#term-Release).
It gives an ordered set of traffic allocations and object changes.
The call is synchronous. It reads the supplied release document,
opens no device, and applies no stage.

## application

The application name from the release topology, such as `checkout`.

## blue_revision

The existing revision named in the release document.

## green_revision

The revision to introduce and promote.

## stages

Each stage has a number, a promotion flag and a resulting estate
revision. `allocations` maps each participating site to its ingress and
the `before` and `after` [weighted targets](weighted-target.md).
The [steps](../estate/plan-step.md) give the ordered object changes.

The first stage can change one site only. Use the site names in its
allocation map to see its scope. The next stage can promote all sites.

<a id="wire-release-plan-diagram"></a>

<!-- diagram: linked plan-flow -->

![The release input enters planning. The result states the allocations to review before any separate execution.](../../../../../docs/guides/plan-flow.svg)

## Usage

Save this program as `application-plan.mts`. Run it from the source
tree or unpacked TypeScript manual with the Node.js binding installed.

<a id="read-site-allocations"></a>

<!-- example-links: dynamic-wire-release-plan -->

```typescript
import { readFileSync } from "node:fs";
import type { Release } from "bigip-control";
import { invoke } from "bigip-control/protocol";

// Read a release from a file, and make its plan. Nothing connects to a device.
const release = JSON.parse(readFileSync("fixtures/estate/checkout-two-site-release.json", "utf8")) as Release;
const plan = invoke("application_plan", release);
// Show how much traffic each site sends to each version after the stage. 10000 is all the traffic.
for (const stage of plan.stages) {
  for (const [site, allocation] of Object.entries(stage.allocations)) {
    console.log(stage.stage, stage.promotion, site, allocation.after.map(item => item.basis_points).join(","));
  }
}
```

```sh
node application-plan.mts
```

Expect stage `1 false east 9500,500`. Promotion is stage 2, with
`0,10000` at east and west. Inspect the share, target and serving
context before you submit a connected stage.

## Related reference

[ObjectId](../adaptor/object-id.md)
· [PlanStep](../estate/plan-step.md)
· [WeightedTarget](weighted-target.md)
· [Two-site checkout](../../../../../docs/design/checkout-workload.md#extend-the-release-to-west)
