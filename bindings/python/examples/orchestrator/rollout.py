# SPDX-License-Identifier: MIT

"""Plan a blue/green or canary release, and print its stages."""

import json
import sys
from pathlib import Path

from bigip_control import application


def weights(targets):
    return " ".join(f"{item.target.name}:{item.basis_points}" for item in targets)


# Pass checkout-two-site-release.json as the first argument.
plan = application.plan(json.loads(Path(sys.argv[1]).read_text(encoding="utf-8")))
print(f"application {plan.application} from {plan.blue_revision} to {plan.green_revision}")
for stage in plan.stages:
    kind = "promotion" if stage.promotion else "canary"
    for site, change in stage.allocations.items():
        print(f"stage {stage.number} {kind} {site} {change.ingress.name}",
              f"before {weights(change.before)} after {weights(change.after)}")
    for step in stage.steps:
        action = "activate" if step.activation else "prepare"
        print(f"step {stage.number} {action} {step.id.authority} {step.id.name}",
              *(f"requires {item.authority} {item.name}" for item in step.requires))
