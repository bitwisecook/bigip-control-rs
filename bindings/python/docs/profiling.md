# Python iRule profiling

[Python manual](index.md) · [Profiling inputs and output](../../../docs/guides/profiling.md)

## Decode a saved timing response

Run `python bindings/python/examples/timing.py /Common/checkout fixtures/profiler/rule-timing.json`
with the Python package installed. The output gives the event, execution count,
minimum cycles and abort count. A dash means the counter was absent.

<!-- example: source bindings/python/examples/timing.py -->

## Sample timing from a connected rule

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`. Run
`python bindings/python/examples/sample_timing.py /Common/checkout` to print
the verified device, appliance warning and event counters. The read uses the
adaptor's bound iControl REST connection.

<!-- example: source bindings/python/examples/sample_timing.py -->

Replay takes a `Capture` with the virtual, iRule, event and log records.
Frames, opcode occurrences and stack counts are Python objects. Counters
are Python integers. The timestamps provide ordering information.

Save as `replay.py` and pass the virtual path, iRule path, event name and
log filename as arguments.

```python
import sys
from pathlib import Path

from f5orchestrator import profile

virtual, rule, event, filename = sys.argv[1:]
capture = profile.Capture(virtual, rule, event, Path(filename).read_text(encoding="utf-8"))
replay = profile.replay(capture)
for row in replay.opcode_stacks:
    print(" → ".join(row.stack), row.count)
```

Disassembly takes a `BytecodeRecord`. Instructions have numeric PCs,
operands, jump targets and optional half-open source ranges. A control
flow object contains basic blocks and edges.

Save as `disassemble.py` and pass a bytecode JSON Lines export.

```python
import json
import sys
from pathlib import Path

from f5orchestrator import profile

line = Path(sys.argv[1]).read_text(encoding="utf-8").splitlines()[0]
row = json.loads(line)
record = profile.BytecodeRecord(
    code_hex=row["code_hex"],
    source_hex=row["source_hex"],
    command_count=row["command_count"],
    command_map_hex=row["command_map_hex"],
    command_map_offsets=tuple(row["command_map_offsets"]),
    literal_hex=tuple(row["literal_hex"]) if row.get("literal_hex") else None,
)
listing = profile.disassemble(record)
for instruction in listing.instructions:
    location = instruction.source.start_line if instruction.source is not None else "?"
    print(instruction.pc, instruction.mnemonic, location, instruction.target_pc)
```
