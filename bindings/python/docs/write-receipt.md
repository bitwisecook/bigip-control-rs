# WriteReceipt

[Python manual](index.md#api-reference)

An attempted write in the fixture: a forward change or a compensation.

## Example

```python
import sys
from pathlib import Path
from bigip_control import FixtureRollout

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

`True` if the write was part of a compensation.

## applied

```python
applied: bool
```

`True` if the fixture applied the change.
