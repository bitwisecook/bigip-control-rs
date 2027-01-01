# SPDX-License-Identifier: MIT

"""Plan a blue/green or canary release and print its stages.

Blue is the old revision, and green is the new one. The plan uses local topology
and strategy data. It does not send changes to a device.
"""

from argparse import ArgumentParser
import json
from pathlib import Path

from bigip_control import application
from bigip_control.model import ObjectId


def typed_release(description, *, direct=False) -> application.Release:
    strategy = description.get("rollout", {"strategy": "blue_green"})
    # Blue/green moves all the traffic in one step. A canary moves it in some stages.
    if direct or strategy["strategy"] == "blue_green":
        rollout = application.BlueGreen()
    elif strategy["strategy"] == "canary":
        rollout = application.Canary(strategy["stages"])
    else:
        raise ValueError(f"Unknown strategy {strategy['strategy']!r}")
    # Each site has one virtual server and two pools, one for each revision.
    ingress = {
        site: application.Ingress(
            ObjectId(**choice["listener"]),
            ObjectId(**choice["blue"]),
            ObjectId(**choice["green"]),
        )
        for site, choice in description["ingress"].items()
    }
    return application.Release(
        description["topology"], description["blue_revision"],
        description["green_revision"], ingress, rollout,
    )


# A weight is in basis points: 10,000 is all the traffic.
def weights(targets: tuple[application.WeightedTarget, ...]) -> str:
    return " ".join(f"{item.target.name}:{item.basis_points}" for item in targets)


def show_allocation(stage: application.ReleaseStage, site: str, change: application.TrafficAllocation):
    # The last stage is the promotion. The stages before it are for the canary.
    kind = "promotion" if stage.promotion else "canary"
    print(f"stage {stage.number} {kind} {site} {change.ingress.name}",
          f"before {weights(change.before)} after {weights(change.after)}")


def show_step(stage: application.ReleaseStage, step: application.StageStep):
    # A step must wait for the steps that it requires.
    action = "activate" if step.activation else "prepare"
    print(f"step {stage.number} {action} {step.id.authority} {step.id.name}",
          *(f"requires {item.authority} {item.name}" for item in step.requires))


def show_plan(plan: application.ReleasePlan):
    print(f"application {plan.application} from {plan.blue_revision} to {plan.green_revision}")
    for stage in plan.stages:
        for site, change in stage.allocations.items():
            show_allocation(stage, site, change)
        for step in stage.steps:
            show_step(stage, step)


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("topology", type=Path, help="release JSON")
    parser.add_argument("--typed", action="store_true", help="build the typed release inputs")
    parser.add_argument("--direct", action="store_true", help="plan a direct blue/green promotion")
    args = parser.parse_args()
    # Read the release from a file. The plan connects to no device and changes nothing.
    description = json.loads(args.topology.read_text(encoding="utf-8"))
    if args.typed or args.direct:
        release = typed_release(description, direct=args.direct)
        result = application.plan(release)
    else:
        result = application.plan(description)
    show_plan(result)


if __name__ == "__main__":
    main()
