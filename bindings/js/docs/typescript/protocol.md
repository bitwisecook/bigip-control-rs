# bigip-control/protocol

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../protocol/index.d.mts)

This subpath is for a tool that speaks the [binding protocol](../../../protocol/docs/README.md), such as a
bridge to another language. A program uses the classes of `bigip-control`.

## invoke

The operation name selects the types of the request and the result. The function runs an
operation that needs no device, in the process of your program.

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

```ts
import { BigipError } from "bigip-control";
import { invoke } from "bigip-control/protocol";

try {
  // The name of the operation selects the type of the result.
  const policy = invoke("monitor_policy", "/Common/tcp");
  if (policy.mode === "all_of") console.log(policy.monitors);
} catch (error) {
  if (error instanceof BigipError) console.error(error.code, error.message);
  else throw error;
}
```

## respond

```ts
export function respond(request: string): string;
```

Takes the JSON text of a request, and returns the JSON text of the reply. A refusal is a part of the reply, so
the function does not throw it.

## Related reference

[`MonitorPolicyFields`](adaptor/monitor-policy.md) · [`PreviewStep`](estate/preview-step.md) · [`ApplicationPlan`](application/application-plan.md) · [`ReplayInput`](profile/replay-input.md) · [`Replay`](profile/replay.md)
