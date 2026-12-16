# SPDX-License-Identifier: MIT

"""A language encodes each v21 route template to the correct request target."""

import argparse
from itertools import zip_longest
from pathlib import Path
import subprocess
import sys
from urllib.parse import quote

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from wrapper_catalogue import rest_routes  # noqa: E402


def fixture(template):
    parameters = []
    encoded = []
    for segment in template.split("/"):
        if segment.startswith(("{", "<")):
            path = f"/Tenant/Apps/object-{len(parameters)}-é%7:443"
            parameters.append(path)
            segment = quote(path.replace("/", "~"), safe="")
        encoded.append(segment)
    return "\t".join((template, *parameters)), "/".join(encoded)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the catalogue fixture client command")
    templates = sorted({row["path"] for row in rest_routes()})
    if not templates:
        raise SystemExit("the v21 catalogue has no templates")
    requests, expected = zip(*(fixture(template) for template in templates), strict=True)
    result = subprocess.run(
        command, input="\n".join(requests) + "\n", encoding="utf-8", capture_output=True, timeout=180,
    )
    if result.returncode:
        raise SystemExit(f"catalogue fixture client failed: {result.stderr}")
    for template, target, actual in zip_longest(templates, expected, result.stdout.splitlines()):
        if actual != target:
            raise SystemExit(f"{template or 'extra output'}: expected {target!r}, received {actual!r}")
    print(f"Verified {len(templates)} offline REST request targets")


if __name__ == "__main__":
    main()
