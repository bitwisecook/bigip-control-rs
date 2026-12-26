# SPDX-License-Identifier: MIT

"""Preview a fixture pool when its absence is known and when its state is unknown."""

import json
from dataclasses import asdict
from pathlib import Path

from bigip_control import estate
from bigip_control.model import ObjectId

fixture = json.loads(Path("fixtures/estate/checkout-rehearsal.json").read_text())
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
other_objects = [item for item in baseline if item.id != pool]

for observation in (
    estate.Observation(estate.ObservationState.VERSIONED_ABSENT, revision="fixture-baseline"),
    estate.Observation(estate.ObservationState.UNKNOWN),
):
    observed_pool = estate.ObservedObject(pool, observation)
    steps = estate.preview(fixture["manifest"], observed=[*other_objects, observed_pool])
    step = next(step for step in steps if step["id"] == asdict(pool))
    print(observation.state.value, "->", step["action"])
