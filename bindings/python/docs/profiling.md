# Python iRule profiling

[Python manual](index.md) · [Profiling inputs and output](../../../docs/guides/profiling.md)

<a id="profiling-source-diagram"></a>

<!-- diagram: linked profiling-flow -->

![A connected timing reply or saved capture enters the profiler. The profiler exposes typed timing, replay and bytecode reports.](../../../docs/guides/profiling-flow.svg)

[Native `RuleTiming`](../../../python-api/api/bigip_control.profile.RuleTiming.html#bigip_control.profile.RuleTiming) · [Native `Capture`](../../../python-api/api/bigip_control.profile.Capture.html#bigip_control.profile.Capture) · [Native `BytecodeRecord`](../../../python-api/api/bigip_control.profile.BytecodeRecord.html#bigip_control.profile.BytecodeRecord)

## Decode a saved timing response

Install the Python package. Then run
`python bindings/python/examples/profile/timing.py /Common/checkout fixtures/profiler/rule-timing.json`.
The output gives the event, the execution count, the minimum cycles and the abort
count. A dash means that the response does not contain the counter.

<a id="decode-timing-example"></a>

<!-- example: source bindings/python/examples/profile/timing.py -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Then run
`python bindings/python/examples/profile/sample_timing.py /Common/checkout`. The script
prints the verified device, the warning from the appliance and the event counters. The
read uses the `RestDriver` that you give to `profile.sample_timing`.

<a id="connected-timing-example"></a>

<!-- example: source bindings/python/examples/profile/sample_timing.py -->

## Replay a saved profiler capture

`profile.replay` reads a `Capture` with the virtual server, the iRule, the event and
the log records. Frames, opcode occurrences and stack counts are Python objects.
Counters are Python integers. The timestamps give the order of the records.

Save this script as `replay.py`. Its arguments are the path of the virtual server, the
path of the iRule, the event name and the name of the log file.

<a id="replay-example"></a>

```python
import sys
from pathlib import Path

from bigip_control import profile

virtual, rule, event, filename = sys.argv[1:]
# Read the output of the profiler for one event of an iRule.
capture = profile.Capture(virtual, rule, event, Path(filename).read_text(encoding="utf-8"))
# Run the output again in memory. This step does not use a device.
replay = profile.replay(capture)
# Show each stack of calls, and how many instructions ran in it.
for row in replay.opcode_stacks:
    print(" → ".join(row.stack), row.count)
```

## Read a saved bytecode export

`profile.disassemble` reads a `BytecodeRecord`. Each instruction has a numeric
program counter, operands, and an optional jump target. Its optional source range is
half-open. The control flow object contains the basic blocks and their edges.

Save this script as `disassemble.py`. Its argument is a bytecode export in JSON Lines.

<a id="disassemble-example"></a>

```python
import json
import sys
from pathlib import Path

from bigip_control import profile

# Read the first record of the file. Each line is one JSON object.
line = Path(sys.argv[1]).read_text(encoding="utf-8").splitlines()[0]
row = json.loads(line)
# Make the record from the bytes and the map between commands and source text.
record = profile.BytecodeRecord(
    code_hex=row["code_hex"],
    source_hex=row["source_hex"],
    command_count=row["command_count"],
    command_map_hex=row["command_map_hex"],
    command_map_offsets=tuple(row["command_map_offsets"]),
    literal_hex=tuple(row["literal_hex"]) if row.get("literal_hex") else None,
)
# Show each instruction with its line in the source of the iRule.
listing = profile.disassemble(record)
for instruction in listing.instructions:
    location = instruction.source.start_line if instruction.source is not None else "?"
    print(instruction.pc, instruction.mnemonic, location, instruction.target_pc)
```
