# SPDX-License-Identifier: MIT

"""Compare starting pool states and rehearse success and rollback.

Use --states to compare all observation states without deploying the fixture.
"""

import json
from argparse import ArgumentParser
from dataclasses import asdict
from pathlib import Path

from bigip_control import estate
from bigip_control.model import ObjectId

def inspect_states(manifest, baseline, pool):
    own = next(item["desired"] for item in manifest["objects"] if item["id"] == asdict(pool))
    previous_value = {**own, "description": "previous"}
    present = {"owner": manifest["application"], "revision": "fixture-read"}
    # Give the preview a different state of the same pool each time.
    cases = (
        ("unknown", estate.Observation(estate.ObservationState.UNKNOWN), "blocked"),
        ("absent", estate.Observation(estate.ObservationState.ABSENT), "blocked"),
        ("versioned_absent", estate.Observation(estate.ObservationState.VERSIONED_ABSENT, revision="fixture-baseline"), "create"),
        ("present matching", estate.Observation(estate.ObservationState.PRESENT, value=own, restorable=True, **present), "already_satisfied"),
        ("present restorable difference", estate.Observation(estate.ObservationState.PRESENT, value=previous_value, restorable=True, **present), "update"),
        ("present unrestorable difference", estate.Observation(estate.ObservationState.PRESENT, value=previous_value, **present), "blocked"),
    )
    other = [item for item in baseline if item.id != pool]
    for label, observation, action in cases:
        evidence = estate.ObservedObject(pool, observation)
        plan = estate.preview(manifest, observed=[*other, evidence])
        # The preview does not write over an object that it does not know. It also needs a
        # revision for an absent object.
        step = next(item for item in plan if item["id"] == asdict(pool))
        assert step["action"] == action
        if observation.state is estate.ObservationState.ABSENT:
            assert "no revision" in step["reason"]
        print(f"{label} -> {action}")


parser = ArgumentParser(description=__doc__)
parser.add_argument("fixture", nargs="?", type=Path, default=Path("fixtures/estate/checkout-rehearsal.json"))
parser.add_argument("--states", action="store_true", help="Compare all observation states in the preview")
args = parser.parse_args()
# Read the estate and its saved state from a file. This connects to no device.
fixture = json.loads(args.fixture.read_text(encoding="utf-8"))
manifest = fixture["manifest"]
baseline = [
    estate.ObservedObject(
        ObjectId(**item["id"]),
        estate.Observation(
            estate.ObservationState(item["observation"]["state"]),
            revision=item["observation"]["revision"],
        ),
    )
    for item in fixture["observed"]
]

pool = ObjectId("east", "ltm/pool", "/Common/checkout-backend")
if args.states:
    inspect_states(manifest, baseline, pool)
    raise SystemExit(0)


# Compare an absent pool that has a revision with an unknown one.
other_objects = [item for item in baseline if item.id != pool]

for observation in (
    estate.Observation(estate.ObservationState.VERSIONED_ABSENT, revision="fixture-baseline"),
    estate.Observation(estate.ObservationState.UNKNOWN),
):
    observed_pool = estate.ObservedObject(pool, observation)
    steps = estate.preview(manifest, observed=[*other_objects, observed_pool])
    step = next(step for step in steps if step["id"] == asdict(pool))
    print(observation.state.value, "->", step["action"])

# Run the same deployment against two simulated targets.
# One target accepts all changes. The other one refuses the last change, which is the publication.
normal_target = estate.FixtureBackend(observed=baseline)
refusing_target = estate.FixtureBackend(
    observed=baseline,
    reject=ObjectId(**manifest["publication"]),
)

for target in (normal_target, refusing_target):
    # After a refusal, the library takes its earlier changes back.
    deployment = estate.Estate(manifest, target)
    result = deployment.deploy()
    pool_after = next(item for item in result.observed if item.id == pool)
    print(result.mode, "->", pool_after.observation.state.value)
