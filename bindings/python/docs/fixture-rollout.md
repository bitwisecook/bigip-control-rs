# FixtureRollout

[Python manual](index.md#api-reference)

> **Deprecated.** Use `Estate(adaptor).transaction(release, stage)` over
> fixture profiles, and `outcome.revert()`. See
> [the estate transaction](adaptor.md#change-many-devices-in-one-transaction).
> `FixtureRollout.from_json` gives a `DeprecationWarning`, and the class goes
> away after one minor version.

Runs an application release against an estate in memory. It opens no connection. Each call uses the checked transitions of the Rust rollout.

## Example

```python
from pathlib import Path
from bigip_control import FixtureRollout

rollout = FixtureRollout.from_json(
    Path("fixtures/estate/checkout-two-site-release.json").read_text()
)
rollout.apply()
assert rollout.weights("east").green == 500
rollout.rollback()
```

## from_json

```python
@staticmethod
def from_json(manifest: str) -> FixtureRollout
```

Validate a release manifest and start the fixture with all traffic on blue. Raises `ValueError` if the release is not valid.

## stage_count

```python
stage_count: int
```

Number of stages in the release plan.

## current_stage

```python
current_stage: int
```

Number of the stage that the fixture processes. The first stage is 1.

## apply

```python
def apply(self, *, reject_site: str | None=None, fail_verification_site: str | None=None) -> RolloutOutcome
```

Advance one stage. `reject_site` simulates a change that the site refuses. `fail_verification_site` simulates a write that succeeds and a verification that fails. Raises `KeyError` for an unknown site.

Types [`RolloutOutcome`](rollout-outcome.md).

## rollback

```python
def rollback(self) -> RolloutOutcome
```

Restore the allocation from the start of the current stage. The outcome lists the objects that are pending.

Types [`RolloutOutcome`](rollout-outcome.md).

## weights

```python
def weights(self, site: str) -> TrafficWeights
```

Return the blue and green allocation of the site. Raises `KeyError` for an unknown site.

Types [`TrafficWeights`](traffic-weights.md).

## writes

```python
writes: list[WriteReceipt]
```

Attempted writes, in order. The list includes the writes that restore an earlier allocation.

Types [`WriteReceipt`](write-receipt.md).
