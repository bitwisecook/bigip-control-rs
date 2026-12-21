# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
"""Project the BIG-IP ConfigSync diagnostic into a JSON report."""
import ast
import json
import re
import subprocess

devices = subprocess.check_output(
    ["/usr/bin/timeout", "8", "/usr/bin/tmsh", "-q", "-c",
     "cd / ; list /cm device recursive self-device"]
).decode("utf-8")
groups = subprocess.check_output(
    ["/usr/bin/timeout", "8", "/usr/bin/tmsh", "-q", "-c",
     "cd / ; list /cm device-group recursive devices auto-sync full-load-on-sync type"]
).decode("utf-8")
dump = subprocess.check_output(
    ["/usr/bin/timeout", "8", "/usr/local/bin/watch_devicegroup_device", "-D"]
).decode("utf-8")
# The monitor wraps each dictionary in its type label. The remaining text is
# a Python literal on the device's Python version. Parse it as data.
literal = re.sub(r"(?m)^(\[|[ ]+)devicegroup_device: ", r"\1", dump)
records = ast.literal_eval(literal.strip())
if not isinstance(records, list):
    raise ValueError("expected ConfigSync rows")
rows = [
    dict(group=row["devicegroup"], device=row["device"], revision=row["commit_id"])
    for row in records
]
print(json.dumps(dict(devices=devices, groups=groups, rows=rows)))
