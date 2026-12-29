# SPDX-License-Identifier: MIT

"""Preview an estate, rehearse its deployment and its rollback, or plan a release.

An estate is an application on more than one device. The program uses a fixture file
and simulated devices, so it needs no BIG-IP system.

    python estate.py preview fixture.json --scf checkout.scf
"""

import argparse
from dataclasses import asdict
import json
from pathlib import Path

from bigip_control import ArchiveDriver, Connection
from bigip_control import application, estate
from bigip_control.estate import Observation, ObservationState
from bigip_control.model import ObjectId


def main():
    parser = argparse.ArgumentParser(description="Preview, rehearse or release an estate")
    parser.add_argument("operation", choices=("preview", "plan", "deploy", "rollback", "release"))
    parser.add_argument("fixture", type=Path)
    parser.add_argument("--scf", type=Path)
    args = parser.parse_args()
    fixture = json.loads(args.fixture.read_text(encoding="utf-8"))
    # Plan a release. The result has the stages and the weights of each stage.
    if args.operation == "release":
        result = application.plan(fixture)
        print(json.dumps(asdict(result), indent=2))
        return
    manifest = fixture["manifest"]
    # Compare the manifest with the objects of an SCF file. This step changes nothing.
    if args.operation == "preview":
        if args.scf is None:
            parser.error("preview requires --scf")
        deployment = estate.Estate(manifest, {"east": ArchiveDriver(Connection.file(args.scf))})
        print(json.dumps(asdict(deployment.preview()), indent=2))
        return

    # The other operations use a simulated target. Give it the objects that it has at the start.
    baselines = [
        estate.ObservedObject(
            identity(item["id"]),
            Observation(**(item["observation"] | {"state": ObservationState(item["observation"]["state"])})),
        )
        for item in fixture.get("observed", ())
    ]
    # To rehearse a rollback, let the target refuse the last object, which is the DNS name.
    reject = identity(manifest["publication"]) if args.operation == "rollback" else None
    deployment = estate.Estate(manifest, estate.FixtureBackend(observed=baselines, reject=reject))
    if args.operation == "plan":
        print(json.dumps(asdict(deployment.preview()), indent=2))
        return

    # Make sure that nothing prevents the deployment.
    check = deployment.check()
    if not check.ready:
        raise SystemExit(check.blockers)
    # Deploy the objects. Each object goes after the objects that it uses.
    # If one write fails, the estate restores the objects that it changed.
    outcome = deployment.deploy()
    print(outcome.mode, outcome.pending)
    for write in outcome.writes:
        name = write.object.path or write.object.name
        print("restore" if write.restoring else "apply", write.object.authority, name, write.applied)
    # Make sure that the target has the correct end state, and that no write is open.
    expected = "rolled_back" if reject else "complete"
    if outcome.mode != expected or outcome.pending:
        raise SystemExit(f"fixture did not reach {expected}")


def identity(item: dict[str, str]) -> ObjectId:
    return ObjectId(item["authority"], item["kind"], item["name"])


if __name__ == "__main__":
    main()
