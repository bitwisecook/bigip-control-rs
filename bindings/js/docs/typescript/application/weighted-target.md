# WeightedTarget

[TypeScript manual](../../../typescript.md#api-reference)
· [ApplicationPlan](application-plan.md#stages)
· [Type declaration](../../../protocol/index.mts)

A `WeightedTarget` associates one object with its planned share of
traffic at an ingress. The same target can have different shares in the
`before` and `after` arrays. A planned share does not measure requests.

## target

The [ObjectId](../adaptor/object-id.md) of the target. Preserve its
authority so that pools with the same name at east and west stay distinct.

## basis_points

An integer share. 10,000 basis points is 100 percent.
A zero share can appear in the plan while the target remains in the
allocation. Use the corresponding site and stage to interpret it.

<a id="wire-target-allocation-diagram"></a>

<!-- diagram: linked plan-flow -->

![Release planning assigns shares to target identities before execution.](../../../../../docs/guides/plan-flow.svg)

## Usage

Get a `WeightedTarget` from the `allocation.after` array of an
[application plan](application-plan.md#usage). For a display, convert
the share to a percentage:

<a id="format-the-assigned-share"></a>

<!-- example-links: dynamic-wire-weighted-target -->

```typescript
import type { WeightedTarget } from "bigip-control/protocol";

function percent(item: WeightedTarget): number {
  return item.basis_points / 100;
}
```

The [complete two-site plan](application-plan.md#read-site-allocations)
returns 500 basis points for east's green target in stage 1. This
function returns `5` for that target.

## Related reference

[ObjectId](../adaptor/object-id.md)
· [Release plans](../../../../../docs/design/checkout-workload.md#extend-the-release-to-west)
