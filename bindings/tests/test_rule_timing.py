# SPDX-License-Identifier: MIT

"""Saved timing keeps all digits of a counter. A response for a different iRule causes an error."""

import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


def check_counters(command, fixture, executions):
    result = subprocess.run(
        [*command, "/Common/checkout", fixture], capture_output=True, text=True, timeout=60, check=False,
    )
    if result.returncode or result.stdout != f"HTTP_REQUEST {executions} 0 -\n":
        raise SystemExit(f"unexpected timing result: {result.stdout!r} {result.stderr!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the timing example command")
    fixture = Path(__file__).resolve().parents[2] / "fixtures/profiler/rule-timing.json"
    check_counters(command, fixture, 9007199254740993)
    with TemporaryDirectory(prefix="bigip-timing-") as directory:
        widest = Path(directory) / "unsigned.json"
        document = json.loads(fixture.read_text(encoding="utf-8"))
        count = (1 << 64) - 1
        document["entries"]["sample"]["nestedStats"]["entries"]["totalExecutions"]["value"] = count
        widest.write_text(json.dumps(document), encoding="utf-8")
        check_counters(command, widest, count)
    wrong_rule = subprocess.run(
        [*command, "/Common/another-rule", fixture], capture_output=True, text=True, timeout=60, check=False,
    )
    if not wrong_rule.returncode or "unexpected rule timing response" not in wrong_rule.stderr:
        raise SystemExit(f"unrelated rule was not rejected: {wrong_rule.stdout!r} {wrong_rule.stderr!r}")


if __name__ == "__main__":
    main()
