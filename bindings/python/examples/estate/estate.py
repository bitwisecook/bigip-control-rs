# SPDX-License-Identifier: MIT

"""Preview an estate from an SCF snapshot, rehearse rollback, or plan a release."""

import argparse
from dataclasses import asdict
import json
from pathlib import Path

from bigip_control import ArchiveDriver, Connection
from bigip_control import application, estate
from bigip_control.estate import Observation, ObservationState
from bigip_control.model import ObjectId


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("preview", "plan", "deploy", "rollback", "release"))
    parser.add_argument("fixture", type=Path)
    parser.add_argument("--scf", type=Path)
    args = parser.parse_args()
    fixture = json.loads(args.fixture.read_text(encoding="utf-8"))
    if args.operation == "release":
        result = application.plan(fixture)
        print(json.dumps(asdict(result), indent=2))
        return
    manifest = fixture["manifest"]
    if args.operation == "preview":
        if args.scf is None:
            parser.error("preview requires --scf")
        deployment = estate.Estate(manifest, {"east": ArchiveDriver(Connection.file(args.scf))})
        print(json.dumps(asdict(deployment.preview()), indent=2))
        return

    baselines = [
        estate.ObservedObject(
            identity(item["id"]),
            Observation(**(item["observation"] | {"state": ObservationState(item["observation"]["state"])})),
        )
        for item in fixture.get("observed", ())
    ]
    reject = identity(manifest["publication"]) if args.operation == "rollback" else None
    deployment = estate.Estate(manifest, estate.FixtureBackend(observed=baselines, reject=reject))
    if args.operation == "plan":
        print(json.dumps(asdict(deployment.preview()), indent=2))
        return

    check = deployment.check()
    if not check.ready:
        raise SystemExit(check.blockers)
    outcome = deployment.deploy()
    print(outcome.mode, outcome.pending)
    for write in outcome.writes:
        name = write.object.path or write.object.name
        print("restore" if write.restoring else "apply", write.object.authority, name, write.applied)
    expected = "rolled_back" if reject else "complete"
    if outcome.mode != expected or outcome.pending:
        raise SystemExit(f"fixture did not reach {expected}")


def identity(item: dict[str, str]) -> ObjectId:
    return ObjectId(item["authority"], item["kind"], item["name"])


if __name__ == "__main__":
    main()
