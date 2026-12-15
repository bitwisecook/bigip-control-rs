# SPDX-License-Identifier: MIT

import sys

from f5orchestrator.adaptor import parse_monitor_policy

expression = sys.argv[1] if len(sys.argv) > 1 else "min 1 of { /Common/Checkout/tcp /Common/https }"
policy = parse_monitor_policy(expression)
print(policy.mode, policy.minimum)
print(*policy.monitors, sep="\n")
