# SPDX-License-Identifier: MIT

"""Check native estate preflight and compensation against the shared fixture."""

import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "docs/design/f5/examples/checkout-rehearsal.json"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    command = parser.parse_args().command
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        parser.error("supply the native example command")

    def execute(path):
        result = subprocess.run([*command, str(path)], check=True, text=True, capture_output=True, timeout=30)
        return result.stdout.splitlines()

    applied = execute(FIXTURE)
    assert applied[:2] == ["blockers 0", "mode complete"], applied
    assert "apply dns /Common/checkout.example.net accepted" in applied, applied
    final = [line.split(" configuration ", 1) for line in applied if line.startswith(("observed 2 ", "observed present "))]
    assert len(final) == 6 and all(isinstance(json.loads(fields[1]), dict) for fields in final), final

    with TemporaryDirectory() as work:
        path = Path(work) / "fixture.json"
        fixture = json.loads(FIXTURE.read_text())
        fixture["reject"] = fixture["manifest"]["publication"]
        path.write_text(json.dumps(fixture), encoding="utf-8")
        rolled_back = execute(path)
        assert rolled_back[:2] == ["blockers 0", "mode rolled_back"], rolled_back
        assert "apply dns /Common/checkout.example.net rejected" in rolled_back, rolled_back
        successful = [line[6:] for line in rolled_back if line.startswith("apply ") and line.endswith(" accepted")]
        restores = [line[8:] for line in rolled_back if line.startswith("restore ")]
        assert len(restores) == 5 and restores == successful[::-1], rolled_back
        assert sum(line.startswith(("observed 4 ", "observed versioned_absent ")) for line in rolled_back) == 6, rolled_back

        fixture["observed"] = []
        path.write_text(json.dumps(fixture), encoding="utf-8")
        blockers = execute(path)
        assert blockers[0] == "blockers 6" and len(blockers) == 7, blockers

        fixture = json.loads(FIXTURE.read_text())
        fixture.update(rollback_after_apply=True, block_drain=True)
        path.write_text(json.dumps(fixture), encoding="utf-8")
        pending = execute(path)
        assert pending[:2] == ["blockers 0", "mode rollback"], pending
        assert sum(line.startswith("pending ") for line in pending) == 6, pending
    print("Native estate preflight, publication, compensation and pending drain verified")


if __name__ == "__main__":
    main()
