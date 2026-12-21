# SPDX-License-Identifier: MIT

"""A language encodes each v21 route template to the correct request target."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from functools import partial
from itertools import zip_longest
from pathlib import Path
import subprocess
import sys
from urllib.parse import quote

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from binding_catalogue import rest_routes  # noqa: E402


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


def verify(command, templates):
    requests, expected = zip(*(fixture(template) for template in templates), strict=True)
    try:
        result = subprocess.run(
            command, input="\n".join(requests) + "\n", encoding="utf-8", capture_output=True, timeout=180,
        )
    except subprocess.TimeoutExpired as error:
        completed = len((error.stdout or b"").splitlines())
        raise SystemExit(f"catalogue fixture client timed out after {completed} of {len(templates)} requests") from error
    if result.returncode:
        raise SystemExit(f"catalogue fixture client failed: {result.stderr}")
    for template, target, actual in zip_longest(templates, expected, result.stdout.splitlines()):
        if actual != target:
            raise SystemExit(f"{template or 'extra output'}: expected {target!r}, received {actual!r}")


def verify_concurrent(command, templates, jobs):
    if jobs == 1:
        verify(command, templates)
        return
    batches = [templates[offset::jobs] for offset in range(jobs)]
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        list(pool.map(partial(verify, command), batches))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jobs", type=int, default=1, help="run independent fixture clients on catalogue batches")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("supply the catalogue fixture client command")
    templates = sorted({row["path"] for row in rest_routes()})
    if not templates:
        raise SystemExit("the v21 catalogue has no templates")
    if not 1 <= args.jobs <= len(templates):
        parser.error("--jobs must be positive and no larger than the catalogue")
    verify_concurrent(command, templates, args.jobs)
    print(f"Verified {len(templates)} offline REST request targets")


if __name__ == "__main__":
    main()
