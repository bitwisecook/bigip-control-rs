# SPDX-License-Identifier: MIT

"""Check lossless counters and rule identity in an offline timing example."""

import argparse
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the timing example command")
    fixture = Path(__file__).resolve().parents[2] / "wrapper/examples/rule-timing.json"
    result = subprocess.run(
        [*command, "/Common/checkout", fixture], capture_output=True, text=True, timeout=60, check=False,
    )
    if result.returncode or result.stdout != "HTTP_REQUEST 9007199254740993 0 -\n":
        raise SystemExit(f"unexpected timing result: {result.stdout!r} {result.stderr!r}")
    wrong_rule = subprocess.run(
        [*command, "/Common/another-rule", fixture], capture_output=True, text=True, timeout=60, check=False,
    )
    if not wrong_rule.returncode or "unexpected rule timing response" not in wrong_rule.stderr:
        raise SystemExit(f"unrelated rule was not rejected: {wrong_rule.stdout!r} {wrong_rule.stderr!r}")


if __name__ == "__main__":
    main()
