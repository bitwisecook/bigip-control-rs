# Preview and rehearse an LTM and GTM deployment in Python

[Python manual](../python.md) · [Estate deployment guide](../../layers/estate-deployment.md)

## Preview with real observations

```python
import json
from pathlib import Path
from f5orchestrator import drivers, estate

examples = Path("docs/design/f5/examples")
fixture = json.loads((examples / "checkout-rehearsal.json").read_text())
result = estate.preview_with_drivers(
    fixture["manifest"],
    connections={"east": drivers.SCF(examples / "checkout.scf")},
)
print(result["steps"])
print(result["diagnostics"])
```

Only the east authority is connected in this example. The plan blocks DNS publication.

## Rehearse apply and rollback

Rehearsal exercises the local fixture. To rehearse rollback, use the Wide IP
as the rejected object and inspect the resulting transaction mode.

```python
from f5orchestrator import estate
from f5orchestrator.adaptor import ObjectId, Observation, ObservationState

manifest = fixture["manifest"]
baselines = [
    estate.ObservedObject(
        ObjectId(**item["id"]),
        Observation(ObservationState.VERSIONED_ABSENT, item["observation"]["revision"]),
    )
    for item in fixture["observed"]
]
result = estate.rehearse(manifest, observed=baselines, reject=ObjectId(**manifest["publication"]))
assert result.mode == "rolled_back"
assert not result.pending
```
