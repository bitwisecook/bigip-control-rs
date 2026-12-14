# ManagedObjectId

[Python manual](../python.md#api-reference)

Identity exposed for a rollout object or receipt.

## Example

```python
import sys
from pathlib import Path
from f5orchestrator import FixtureRollout

# Pass checkout-two-site-release.json as the first argument.
rollout = FixtureRollout.from_json(Path(sys.argv[1]).read_text(encoding="utf-8"))
rollout.apply()
for receipt in rollout.writes:
    print(receipt.object.authority, receipt.object.path)
```

## authority

```python
authority: str
```

Configuration authority that owns the object.

## path

```python
path: str
```

Qualified object path.
