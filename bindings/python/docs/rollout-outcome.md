# RolloutOutcome

[Python manual](index.md#api-reference)

The result of a transition, with the objects that you must reconcile.

## Example

```python
import sys
from pathlib import Path
from bigip_control import FixtureRollout

# Pass checkout-two-site-release.json as the first argument.
rollout = FixtureRollout.from_json(Path(sys.argv[1]).read_text(encoding="utf-8"))
rollout.apply()
result = rollout.apply(reject_site="west")
print(result.mode, result.failure)
for item in result.pending:
    print(item.authority, item.path)
```

## mode

```python
mode: RolloutMode
```

State of the rollout after the transition.

Types [`RolloutMode`](rollout-mode.md).

## failure

```python
failure: str | None
```

Diagnostic of the original failure, or `None` if the transition reported no failure.

## pending

```python
pending: list[ManagedObjectId]
```

Identities of the objects that you must still reconcile or compensate.

Types [`ManagedObjectId`](managed-object-id.md).
