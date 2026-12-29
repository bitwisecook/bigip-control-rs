# Replay

[TypeScript manual](../../../typescript.md#api-reference)
· [Binding protocol](../protocol.md#profile_replay)
· [Type declaration](../../../protocol/index.mts)

A `Replay` is the wire report from one saved profiler capture.
It gives ordered frames and counts for the selected event. Use
[ReplayInput](replay-input.md) to choose the virtual, rule and event.
The report describes the saved records. It does not measure instruction
duration.

## frames

Each frame gives its kind, subject, optional parent frame index, capture
line bounds, raw times, flow ID and TMM. A null final line or time
marks an incomplete frame.

## instructions

Each entry gives an opcode and its parent frame index and line number.

## command_stacks

Distinct command stacks with counts from the trace. The count is exact
decimal text.

## opcode_stacks

Distinct opcode stacks with counts from the trace. Use `BigInt` for
arithmetic on the wire count.

## incomplete_events

The number of events whose records are incomplete.

## malformed_lines

The capture line numbers that could not be decoded.

## unattributed_records

The number of records that the report could not attach to an occurrence.

## capture_notices

The notice positions in the capture. Retain them when reporting its
limitations.

<a id="wire-replay-report-diagram"></a>

<!-- diagram: linked dynamic-typescript-profiling-flow -->

![The replay report contains frames, counts and capture diagnostics.](../../../../../docs/guides/profiling-flow.svg)

## Usage

Use the report from the [complete replay input example](replay-input.md#replay-the-saved-branch-trace).
Use exact arithmetic if you sum the reported counts:

<a id="sum-wire-stack-counts"></a>

<!-- example-links: dynamic-wire-replay -->

```typescript
import type { Replay } from "bigip-control/protocol";

function sumOpcodeCounts(report: Replay): bigint {
  return report.opcode_stacks.reduce((total, entry) => total + BigInt(entry.count), 0n);
}
```

The fixture returns `118n` across 13 opcode stack entries. Its four
diagnostic fields report no capture fault. Check those fields in each
report before you use its counts.

[Profiling types](../operation-types.md#profiling)
· [Trace replay and its limits](../../../../protocol/docs/profile-replay.md)
