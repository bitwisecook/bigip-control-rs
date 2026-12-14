# SPDX-License-Identifier: MIT

"""Preview an estate from an SCF snapshot, rehearse rollback, or plan a release."""

import argparse
import json
from pathlib import Path

from f5orchestrator import drivers, estate, invoke
from f5orchestrator.adaptor import ObjectId, Observation, ObservationState


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("preview", "plan", "deploy", "rollback", "release"))
    parser.add_argument("fixture", type=Path)
    parser.add_argument("--scf", type=Path)
    args = parser.parse_args()
    fixture = json.loads(args.fixture.read_text(encoding="utf-8"))
    if args.operation in ("release", "plan"):
        operation = "application_plan" if args.operation == "release" else "estate_preview"
        result = invoke(operation, fixture)
        if "error" in result:
            raise SystemExit(result["error"]["message"])
        print(json.dumps(result["result"], indent=2))
    elif args.operation == "preview":
        if args.scf is None:
            parser.error("preview requires --scf")
        result = estate.preview_with_drivers(
            fixture["manifest"], connections={"east": drivers.SCF(args.scf)}
        )
        print(json.dumps(result, indent=2))
    else:
        manifest = fixture["manifest"]
        baselines = [
            estate.ObservedObject(
                ObjectId(**item["id"]),
                Observation(ObservationState.VERSIONED_ABSENT, item["observation"]["revision"]),
            )
            for item in fixture["observed"]
        ]
        reject = ObjectId(**manifest["publication"]) if args.operation == "rollback" else None
        target = estate.FixtureBackend(observed=baselines, reject=reject)
        check = estate.check_deployment(manifest, target)
        if not check.ready:
            raise SystemExit(check.blockers)
        outcome = estate.deploy(manifest, target)
        print(outcome.mode, outcome.pending)
        expected = "rolled_back" if reject else "complete"
        if outcome.mode != expected or outcome.pending:
            raise SystemExit(f"fixture did not reach {expected}")


if __name__ == "__main__":
    main()
