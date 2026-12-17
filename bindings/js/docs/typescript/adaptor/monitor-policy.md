# MonitorPolicy

[TypeScript manual](../../../typescript.md#api-reference) · [Declarations](../../../adaptor/index.d.mts)

Monitor policy. Test `mode` first, because only some modes have `minimum` and `monitors`.

```ts
export type MonitorPolicy =
  | { mode: "inherit" | "disabled" }
  | { mode: "all_of"; monitors: string[] }
  | { mode: "at_least"; minimum: number; monitors: string[] };
```

## Usage

To select one type of the union, compare `mode`. Only `at_least` has `minimum`. `at_least` and `all_of` have `monitors`.
