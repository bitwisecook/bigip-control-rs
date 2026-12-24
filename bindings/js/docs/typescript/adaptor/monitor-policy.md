# MonitorPolicyFields

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../protocol/index.d.mts)

Result of the `monitor_policy` operation. For qualified object paths, use the class
`MonitorPolicy`. Test `mode` first, because only some modes have `minimum` and `monitors`.

```ts
export type MonitorPolicyFields =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };
```

## Usage

To select one type of the union, compare `mode`. Only `at_least` has `minimum`. `at_least` and `all_of` have `monitors`.
