# SPDX-License-Identifier: MIT

"""Show the parts of a monitor rule.

The program parses text. It does not connect to a device.

    python monitor_policy.py "min 1 of { /Common/tcp /Common/https }"

To check the supported modes and a refused expression, run:

    python monitor_policy.py --fixture
"""

import sys

from bigip_control.errors import InvalidError
from bigip_control.model import MonitorPolicy, parse_monitor_policy

def run_fixture():
    policy: MonitorPolicy = parse_monitor_policy("min 1 of { /Common/Checkout/tcp /Common/https }")
    assert policy.mode == "at_least" and policy.minimum == 1
    assert policy.monitors == ("/Common/Checkout/tcp", "/Common/https")
    print(f"Quorum: {policy.minimum} of {len(policy.monitors)}")

    all_monitors = parse_monitor_policy("/Common/Checkout/tcp and /Common/https")
    assert all_monitors.mode == "all_of" and all_monitors.minimum is None
    assert all_monitors.monitors == policy.monitors
    inherited = parse_monitor_policy("default")
    disabled = parse_monitor_policy("none")
    assert inherited.mode == "inherit" and inherited.minimum is None and not inherited.monitors
    assert disabled.mode == "disabled" and disabled.minimum is None and not disabled.monitors
    print(f"Other modes: {all_monitors.mode}, {inherited.mode}, {disabled.mode}")

    try:
        parse_monitor_policy("min 3 of { /Common/Checkout/tcp /Common/https }")
    except InvalidError as error:
        assert error.code == "bigip.protocol.invalid-request"
        print(f"Refused: {error.code}")
    else:
        raise AssertionError("Expected the invalid quorum to be refused")


if sys.argv[1:] == ["--fixture"]:
    run_fixture()
    sys.exit(0)


# Without an argument, use a rule in which one of two monitors must succeed.
expression = sys.argv[1] if len(sys.argv) > 1 else "min 1 of { /Common/Checkout/tcp /Common/https }"
# Parse the text of the rule. Text that is not a rule raises an error.
policy = parse_monitor_policy(expression)
# Show how many monitors must succeed, and then the name of each monitor.
print(policy.mode, policy.minimum)
print(*policy.monitors, sep="\n")
