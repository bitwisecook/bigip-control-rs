# PreviewStep

[TypeScript manual](../../../typescript.md#api-reference)
· [Binding protocol](../protocol.md#estate_preview)
· [Type declaration](../../../protocol/index.mts)

A `PreviewStep` is a [PlanStep](plan-step.md) after comparison with the
supplied [observations](../../../../../docs/glossary.rst#term-Observation).
`invoke("estate_preview", input)` runs synchronously. It makes no device
request and creates no run. Its result has the following extra fields.

## action

The proposed effect. Use `create` for a new object with a versioned
absence. `update` proposes a change to an existing object.
`already_satisfied` requires no planned write. `blocked` means the input
did not prove a checked change for this step.

## reason

A string for a blocker, or `null`. Keep the reason together with the
complete [ObjectId](../adaptor/object-id.md). For missing evidence,
obtain a current observation before you review another preview.

<a id="wire-preview-diagram"></a>

<!-- diagram: linked plan-flow -->

![The preview compares intent and evidence without submitting a change.](../../../../../docs/guides/plan-flow.svg)

## Usage

The protocol returns plain JSON-shaped fields. The
[EstatePreviewStep interface](../../../../../typescript-api/interfaces/EstatePreviewStep.html)
used by the high-level estate classes also offers an object path through
its identity wrapper.

### Run the checked input

Save this program as `preview-steps.mts`. Run it from the source tree
or unpacked TypeScript manual with the Node.js binding installed.

<a id="read-the-preview-steps"></a>

<!-- example-links: dynamic-wire-preview-step -->

```typescript
import { readFileSync } from "node:fs";
import { invoke, type EstateInput } from "bigip-control/protocol";

const input = JSON.parse(readFileSync("fixtures/estate/checkout-estate.json", "utf8")) as EstateInput;
for (const step of invoke("estate_preview", input)) {
  const { authority, name } = step.id;
  console.log(authority, name, step.action, step.reason ?? "");
}
```

```sh
node preview-steps.mts
```

Expect a `create` for `east /Common/checkout-backend`. The other four
steps are `blocked` with `observation is missing or incomplete`. The
fixture supplies a versioned absence for the pool only.

## Related reference

[PlanStep](plan-step.md)
· [estate_preview request and result](../../../../protocol/docs/estate-preview.md)
· [Preview and prepare checkout](../../../../../docs/design/checkout-workload.md#preview-and-prepare)
