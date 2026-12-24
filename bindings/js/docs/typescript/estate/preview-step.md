# PreviewStep

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../protocol/index.d.mts)

Plan step after comparison with the observations. `reason` explains a blocked action.

```ts
export type PreviewStep = PlanStep & {
  action: "create" | "update" | "already_satisfied" | "blocked";
  reason: string | null;
};
```

## Usage

If `action` is `blocked`, read `reason`.

## Related reference

[`PlanStep`](plan-step.md)
