# SPDX-License-Identifier: MIT

"""Show the parts of a monitor rule.

The program parses text. It does not connect to a device.

    python monitor_policy.py "min 1 of { /Common/tcp /Common/https }"
"""

import sys

from bigip_control.model import parse_monitor_policy

# Without an argument, use a rule in which one of two monitors must succeed.
expression = sys.argv[1] if len(sys.argv) > 1 else "min 1 of { /Common/Checkout/tcp /Common/https }"
# Parse the text of the rule. Text that is not a rule raises an error.
policy = parse_monitor_policy(expression)
# Show how many monitors must succeed, and then the name of each monitor.
print(policy.mode, policy.minimum)
print(*policy.monitors, sep="\n")
