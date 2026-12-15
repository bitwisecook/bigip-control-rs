# SPDX-License-Identifier: MIT

"""Check that native estate previews retain read failures without guessing state."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile

FIXTURES = Path(__file__).resolve().parents[2] / "docs/design/f5/examples"


def main(command: list[str]) -> None:
    with tempfile.TemporaryDirectory() as directory:
        manifest = Path(directory) / "manifest.json"
        fixture = json.loads((FIXTURES / "checkout-rehearsal.json").read_text())
        manifest.write_text(json.dumps(fixture["manifest"]))
        invocation = [*command, str(manifest), str(FIXTURES / "checkout.scf")]
        result = subprocess.run(invocation, check=True, capture_output=True, text=True, timeout=30)
        assert result.stdout.splitlines() == [
            "preview already_satisfied east /Common/checkout-tcp",
            "preview blocked east /Common/checkout-backend",
            "preview blocked east /Common/checkout",
            "preview blocked dns /Common/checkout-east",
            "preview blocked dns /Common/checkout-a",
            "preview blocked dns /Common/checkout.example.net",
            "diagnostic dns /Common/checkout-east: no driver for this authority",
            "diagnostic dns /Common/checkout-a: no driver for this authority",
            "diagnostic dns /Common/checkout.example.net: no driver for this authority",
        ], result.stdout
        invalid = subprocess.run([*invocation, "unknown"], capture_output=True, text=True, timeout=30)
        assert invalid.returncode and "unknown authority unknown" in invalid.stderr, invalid


if __name__ == "__main__":
    main(sys.argv[2:] if sys.argv[1:2] == ["--"] else sys.argv[1:])
