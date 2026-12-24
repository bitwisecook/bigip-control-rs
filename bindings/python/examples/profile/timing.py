# SPDX-License-Identifier: MIT

"""Show how long the events of an iRule take, from a saved response of a device.

The program reads a file. It does not connect to a device.

    python timing.py /Common/redirect timing.json
"""

from pathlib import Path
import sys

from bigip_control.profile import parse_timing

# The file has the JSON response of iControl REST for the statistics of this iRule.
rule, path = sys.argv[1:]
# Parse the text into one row for each event.
timing = parse_timing(rule, Path(path).read_text(encoding="utf-8"))
# Show how many times the event ran, its shortest time in CPU cycles, and its aborts.
# A sign "-" is a number that the response does not have.
for row in timing.events:
    columns = (row.executions, row.min_cycles, row.aborts)
    print(row.event, *("-" if value is None else value for value in columns))
