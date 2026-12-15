# SPDX-License-Identifier: MIT

"""Check a native application-plan example against the shared two-site release."""

import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "docs/design/f5/examples/checkout-two-site-release.json"
BLUE = "/Common/checkout-backend"
GREEN = "/Common/checkout-green"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    command = parser.parse_args().command
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        parser.error("supply the native example command")
    release = json.loads(FIXTURE.read_text())
    output = subprocess.run([*command, str(FIXTURE)], check=True, text=True, capture_output=True, timeout=30)
    header, *lines = output.stdout.splitlines()
    expected_header = f'application checkout from {release["blue_revision"]} to {release["green_revision"]}'
    assert header == expected_header, header
    expected_stages = [
        f"stage 1 canary east /Common/checkout before {BLUE}:10000 {GREEN}:0 after {BLUE}:9500 {GREEN}:500",
        f"stage 2 promotion east /Common/checkout before {BLUE}:9500 {GREEN}:500 after {BLUE}:0 {GREEN}:10000",
        f"stage 2 promotion west /Common/checkout before {BLUE}:10000 {GREEN}:0 after {BLUE}:0 {GREEN}:10000",
    ]
    assert [line for line in lines if line.startswith("stage ")] == expected_stages, output.stdout
    assert f"step 1 activate east /Common/checkout requires east {BLUE} requires east {GREEN}" in lines, output.stdout
    with TemporaryDirectory() as work:
        invalid = Path(work) / "invalid-release.json"
        release["rollout"]["stages"][0]["west"] = 0
        invalid.write_text(json.dumps(release), encoding="utf-8")
        rejected = subprocess.run([*command, str(invalid)], text=True, capture_output=True, timeout=30)
        assert rejected.returncode != 0 and "green weights must increase" in rejected.stderr, rejected
    print("Native canary plan, ordered prerequisites and invalid release verified")


if __name__ == "__main__":
    main()
