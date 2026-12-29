# PlanStep

[TypeScript manual](../../../typescript.md#api-reference)
· [Binding protocol](../protocol.md#estate_preview)
· [Type declaration](../../../protocol/index.mts)

A `PlanStep` gives one target and its direct prerequisites in a wire
[plan](../../../../../docs/design/planning.md#how-the-planner-compiles-a-plan). The protocol returns
steps in dependency order. A step does not say that the target is ready,
that its authority accepted a change, or that traffic switched.

## id

The [ObjectId](../adaptor/object-id.md) of the target. For a publication
step this can be a Wide IP on the DNS authority.

## requires

The direct dependencies as an array of [ObjectId](../adaptor/object-id.md)
values. In the [checkout input](../../../../../fixtures/estate/checkout-estate.json),
`dns:gtm/wideip/a:/Common/checkout.example.net` requires
`dns:gtm/pool/a:/Common/checkout-a`.

## activation

A Boolean flag for a step that publishes or switches the application.
In the checkout input the Wide IP has `activation: true`. Inspect the
[DNS publication gate](../../../../../docs/design/checkout-workload.md#preview-and-prepare)
before executing a connected change.

<a id="wire-plan-diagram"></a>

<!-- diagram: linked plan-flow -->

![Planning orders the prerequisites. Admission and execution use later evidence.](../../../../../docs/guides/plan-flow.svg)

## Usage

Use the order from the protocol. Retain the complete IDs when you
report a dependency. This function accepts one wire step:

<a id="identify-the-prerequisites"></a>

<!-- example-links: dynamic-wire-plan-step -->

```typescript
import type { PlanStep } from "bigip-control/protocol";

function prerequisiteNames(step: PlanStep): string[] {
  return step.requires.map(id => `${id.authority}:${id.kind}:${id.name}`);
}
```

With the checkout Wide IP, the function returns
`["dns:gtm/pool/a:/Common/checkout-a"]`. Use the
[complete preview program](preview-step.md#run-the-checked-input) to
get that step from the fixture.

## Related reference

[PreviewStep](preview-step.md)
· [EstatePlanStep](../../../../../typescript-api/interfaces/EstatePlanStep.html)
· [Place and deploy checkout](../../../../../docs/design/checkout-workload.md)
