# Replay

[TypeScript manual](../../typescript.md#api-reference) · [Declarations](../../index.d.mts)

Frame order, observed opcodes, per-stack counts and capture diagnostics.

```ts
export interface Replay {
  frames: Occurrence[];
  instructions: Array<{ opcode: string; parent: number; line: number }>;
  command_stacks: Array<{ stack: string[]; count: Counter }>;
  opcode_stacks: Array<{ stack: string[]; count: Counter }>;
  incomplete_events: number;
  malformed_lines: number[];
  unattributed_records: number;
  capture_notices: number[];
}
```

## frames

```ts
frames: Occurrence[];
```

## instructions

```ts
instructions: Array<{ opcode: string; parent: number; line: number }>;
```

## command_stacks

```ts
command_stacks: Array<{ stack: string[]; count: Counter }>;
```

## opcode_stacks

```ts
opcode_stacks: Array<{ stack: string[]; count: Counter }>;
```

## incomplete_events

```ts
incomplete_events: number;
```

## malformed_lines

```ts
malformed_lines: number[];
```

## unattributed_records

```ts
unattributed_records: number;
```

## capture_notices

```ts
capture_notices: number[];
```

## Usage

Use the [profiling types](operation-types.md#profiling) and the [wire reference](../../../protocol/docs/profile-replay.md) for frame fields. Convert decimal string counts to `bigint` for arithmetic.
