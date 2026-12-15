# MonitorPolicy

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../index.d.mts)

Managed monitor expression. Branch on mode before reading quorum or monitor paths.

```ts
export type MonitorPolicy =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };
```

## Usage

Narrow the union on `mode`. The `at_least` variant supplies `minimum`; `at_least` and `all_of` supply `monitors`.
