# ReplayInput

[TypeScript manual](../../../typescript.md#api-reference)
· [Binding protocol](../protocol.md#profile_replay)
· [Type declaration](../../../protocol/index.mts)

A `ReplayInput` selects one virtual server, iRule and event from a saved
capture. Give the captured profiler text. The replay runs synchronously
and does not contact a device.

## virtual_path

The qualified virtual server path in the capture.

## rule

The qualified iRule path in the capture.

## event

The event name from the capture, such as `HTTP_REQUEST`.

## records

The original profiler text. Keep its line breaks so that result line
numbers can identify the source records.

## newest_first

Set this optional Boolean to `true` if the capture lists the newest
records first. The default is `false`.

<a id="wire-replay-input-diagram"></a>

<!-- diagram: linked dynamic-typescript-profiling-flow -->

![The replay operation selects records from a saved profiler capture and returns a report.](../../../../../docs/guides/profiling-flow.svg)

## Usage

Save this program as `replay-input.mts`. Run it from the source tree
or unpacked TypeScript manual with the Node.js binding installed.

<a id="replay-the-saved-branch-trace"></a>

<!-- example-links: dynamic-wire-replay-input -->

```typescript
import { readFileSync } from "node:fs";
import { invoke, type ReplayInput } from "bigip-control/protocol";

// Name the virtual server, the iRule and the event, and give the recorded lines.
const input: ReplayInput = {
  virtual_path: "/Common/checkout_vs",
  rule: "/Common/checkout_branch",
  event: "HTTP_REQUEST",
  records: readFileSync("fixtures/profiler/branch-trace.txt", "utf8"),
};
// Make the profile from the record. Nothing connects to a device.
const report = invoke("profile_replay", input);
console.log(report.frames[0]?.frame, report.opcode_stacks.length);
```

```sh
node replay-input.mts
```

The [saved branch trace](../../../../../fixtures/profiler/branch-trace.txt)
returns `event 13`. Inspect the [Replay](replay.md) fields before
using the report to compare executions.
