# WriteReceipt

[Python manual](../python.md#api-reference)

A forward write or compensation attempt recorded by the fixture.

## Example

```python
import sys
from pathlib import Path
from f5orchestrator import FixtureRollout

# Pass checkout-two-site-release.json as the first argument.
rollout = FixtureRollout.from_json(Path(sys.argv[1]).read_text(encoding="utf-8"))
rollout.apply()
for receipt in rollout.writes:
    print(receipt.object.path, receipt.restoring, receipt.applied)
```

## object

```python
object: ManagedObjectId
```

Identity of the configuration object.

Types [`ManagedObjectId`](managed-object-id.md).

## restoring

```python
restoring: bool
```

Whether the write was part of compensation.

## applied

```python
applied: bool
```

Whether the fixture applied the change.
