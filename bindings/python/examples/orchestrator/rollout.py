# SPDX-License-Identifier: MIT

"""Plan a blue/green or canary release, and print its stages.

Blue is the old revision, and green is the new one. The program makes a plan and
changes nothing.

    python rollout.py checkout-two-site-release.json
"""

import json
import sys
from pathlib import Path

from bigip_control import application


# A weight is in basis points: 10,000 is all the traffic.
def weights(targets):
    return " ".join(f"{item.target.name}:{item.basis_points}" for item in targets)


# Read the release from the file. It has the sites, the two revisions and the strategy.
plan = application.plan(json.loads(Path(sys.argv[1]).read_text(encoding="utf-8")))
# Each stage moves more traffic to green. The last stage is the promotion.
print(f"application {plan.application} from {plan.blue_revision} to {plan.green_revision}")
for stage in plan.stages:
    kind = "promotion" if stage.promotion else "canary"
    # Show the weights of each site before and after the stage.
    for site, change in stage.allocations.items():
        print(f"stage {stage.number} {kind} {site} {change.ingress.name}",
              f"before {weights(change.before)} after {weights(change.after)}")
    # Show the steps in order. A step waits for the steps that it requires.
    for step in stage.steps:
        action = "activate" if step.activation else "prepare"
        print(f"step {stage.number} {action} {step.id.authority} {step.id.name}",
              *(f"requires {item.authority} {item.name}" for item in step.requires))
