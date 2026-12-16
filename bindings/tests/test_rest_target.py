# SPDX-License-Identifier: MIT

"""The request target example encodes a valid pool path and rejects an invalid one."""

import argparse
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the catalogue example command")
    result = subprocess.run(command, capture_output=True, text=True, timeout=180)
    if result.returncode:
        raise SystemExit(f"request target example failed: {result.stderr}")
    output = result.stdout
    expected = ("/mgmt/tm/ltm/pool/~Common~app~pool/members/~Common~2001%3Adb8%3A%3A1%257.443"
                "?%24select=fullPath%2Cgeneration&name=a%20%26%20b\n")
    if output != expected:
        raise SystemExit(f"unexpected request target: {output!r}")
    rejected = subprocess.run([*command, "/Common/../pool"], capture_output=True, text=True, timeout=180)
    if rejected.returncode == 0 or "invalid BIG-IP route argument" not in rejected.stderr:
        raise SystemExit(f"invalid route parameter was not rejected: {rejected.stderr}")


if __name__ == "__main__":
    main()
