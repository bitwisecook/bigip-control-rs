# bigip-control/protocol

[TypeScript manual](../../typescript.md#api-reference) · [Source](../../protocol/index.mts)

[JavaScript examples](../javascript/protocol.md)
· [Binding protocol](../../../protocol/docs/README.md)

Use this subpath for a custom integration that needs an offline protocol operation. The calls run synchronously in the Node.js process without
contacting a device. Use the high-level
[adaptor](../../README.md#open-an-adaptor) for checked device changes.

<a id="typescript-wire-protocol-flow"></a>

<!-- diagram: linked dynamic-typescript-wire-protocol-flow -->

![The TypeScript overload selects the wire result type from the operation name.](../../../diagrams/wire-protocol-flow.svg)

## invoke

The overload selects the input and result types by operation name.
A protocol refusal throws [BigipError](../../../../typescript-api/classes/BigipError.html).

### monitor_policy

```ts
export function invoke(operation: "monitor_policy", input: string): MonitorPolicyFields;
```

[Input, result and runnable example](../../../protocol/docs/monitor-policy.md)

### estate_preview

```ts
export function invoke(operation: "estate_preview", input: EstateInput): PreviewStep[];
```

[Input, result and runnable example](../../../protocol/docs/estate-preview.md)

### application_plan

```ts
export function invoke(operation: "application_plan", input: Release): ApplicationPlan;
```

[Input, result and runnable example](../../../protocol/docs/application-plan.md)

### profile_replay

```ts
export function invoke(operation: "profile_replay", input: ReplayInput): Replay;
```

[Input, result and runnable example](../../../protocol/docs/profile-replay.md)

### profile_disassemble

```ts
export function invoke(operation: "profile_disassemble", input: string): Disassembly;
```

[Input, result and runnable example](../../../protocol/docs/profile-disassemble.md)

### Example

This complete example selects a result variant by its `mode`.

<a id="read-the-typed-monitor-result"></a>

<!-- example-links: dynamic-typescript-protocol-invoke -->

```typescript
import { BigipError } from "bigip-control";
import { invoke } from "bigip-control/protocol";

try {
  // The name of the operation selects the type of the result.
  const policy = invoke("monitor_policy", "/Common/tcp");
  if (policy.mode === "all_of") console.log(policy.monitors.join(" "));
} catch (error) {
  if (error instanceof BigipError) console.error(error.code, error.message);
  else throw error;
}
```

Save the code as `typed-monitor-result.mts` and run
`node typed-monitor-result.mts` with the Node.js binding installed.
Expect `/Common/tcp`.

## respond

```ts
export function respond(request: string): string;
```

Pass the JSON text of the versioned request. The function returns JSON
text for the response envelope. A protocol refusal appears in the
returned `error` field. A non-string argument or failure to run the
module can throw an exception.

[Complete refusal example](../javascript/protocol.md#read-a-protocol-refusal)
· [Response fields](../../../protocol/docs/README.md#response)

## Related reference

[`MonitorPolicyFields`](adaptor/monitor-policy.md) · [`PreviewStep`](estate/preview-step.md) · [`ApplicationPlan`](application/application-plan.md) · [`ReplayInput`](profile/replay-input.md) · [`Replay`](profile/replay.md)
