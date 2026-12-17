# invoke

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../index.d.mts)

The operation name selects the types of the request and the result.

## monitor_policy

```ts
export function invoke(operation: "monitor_policy", input: string, options?: Options): MonitorPolicy;
```

[Input, result and runnable example](../../../protocol/docs/monitor-policy.md)

## estate_preview

```ts
export function invoke(operation: "estate_preview", input: EstateInput, options?: Options): PreviewStep[];
```

[Input, result and runnable example](../../../protocol/docs/estate-preview.md)

## application_plan

```ts
export function invoke(operation: "application_plan", input: Release, options?: Options): ApplicationPlan;
```

[Input, result and runnable example](../../../protocol/docs/application-plan.md)

## profile_replay

```ts
export function invoke(operation: "profile_replay", input: ReplayInput, options?: Options): Replay;
```

[Input, result and runnable example](../../../protocol/docs/profile-replay.md)

## profile_disassemble

```ts
export function invoke(operation: "profile_disassemble", input: string, options?: Options): Disassembly;
```

[Input, result and runnable example](../../../protocol/docs/profile-disassemble.md)

## Example

```ts
import { BindingError, invoke } from "./index.mjs";

try {
  const policy = invoke("monitor_policy", "/Common/tcp", { timeout: 5000 });
  if (policy.mode === "all_of") console.log(policy.monitors);
} catch (error) {
  if (error instanceof BindingError) console.error(error.code, error.message);
  else throw error;
}
```

## Related reference

[`MonitorPolicy`](adaptor/monitor-policy.md) · [`PreviewStep`](estate/preview-step.md) · [`ApplicationPlan`](application/application-plan.md) · [`ReplayInput`](profile/replay-input.md) · [`Replay`](profile/replay.md) · [`Options`](options.md)
