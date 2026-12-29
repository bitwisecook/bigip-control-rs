# profile_replay

[Protocol reference](README.md)

## Input

An object with the strings `virtual_path`, `rule`, `event` and `records`.
`records` contains the captured profiler text. If the newest line of the capture
is first, set `newest_first` to true. The default is false.

## Output

- `frames` gives the kind, subject and parent of each frame. It also gives the lines and raw times in the capture, the flow and the TMM.
- `instructions` gives each opcode, its parent frame and its line in the capture.
- `command_stacks` and `opcode_stacks` give each stack with its count as a decimal string.
- `incomplete_events`, `malformed_lines`, `unattributed_records` and `capture_notices` show the limits of the capture.

The parent of a frame is an index into the `frames` array. The counts and the order
come from the trace records. These records do not measure the duration of an
instruction, so do not calculate one from the raw times.

## Example

From the repository root, replay the [branch trace fixture](../../../fixtures/profiler/branch-trace.txt).

```sh
jq -n --rawfile records fixtures/profiler/branch-trace.txt '
  {version:1, operation:"profile_replay", input:{
    virtual_path:"/Common/checkout_vs",
    rule:"/Common/checkout_branch",
    event:"HTTP_REQUEST", records:$records
  }}' |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin | jq '.result.opcode_stacks[:3]'
```
