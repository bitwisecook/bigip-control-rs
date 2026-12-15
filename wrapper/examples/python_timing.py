# SPDX-License-Identifier: MIT

from pathlib import Path
import sys

from f5orchestrator.profile import parse_timing

rule, path = sys.argv[1:]
timing = parse_timing(rule, Path(path).read_text(encoding="utf-8"))
for row in timing.events:
    columns = (row.executions, row.min_cycles, row.aborts)
    print(row.event, *("-" if value is None else value for value in columns))
