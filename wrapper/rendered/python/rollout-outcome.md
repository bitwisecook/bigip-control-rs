# RolloutOutcome

[Python manual](../python.md#api-reference)

A transition result and any work that still needs reconciliation.

## Example

```python
import sys
from pathlib import Path
from f5orchestrator import FixtureRollout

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

Resulting state of the fixture rollout.

Types [`RolloutMode`](rollout-mode.md).

## failure

```python
failure: str | None
```

Original failure diagnostic, or `None` if one was not reported.

## pending

```python
pending: list[ManagedObjectId]
```

Object identities still requiring reconciliation or compensation.

Types [`ManagedObjectId`](managed-object-id.md).
