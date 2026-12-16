# RolloutMode

[Python manual](index.md#api-reference)

The direction or the final state of a rollout.

## Example

```python
import sys
from pathlib import Path
from bigip_control import FixtureRollout, RolloutMode

# Pass checkout-two-site-release.json as the first argument.
rollout = FixtureRollout.from_json(Path(sys.argv[1]).read_text(encoding="utf-8"))
rollout.apply()
result = rollout.rollback()
assert result.mode == RolloutMode.RolledBack
```

## Apply

```python
Apply: ClassVar[RolloutMode]
```

The rollout applies the planned stages.

## Rollback

```python
Rollback: ClassVar[RolloutMode]
```

Compensation is not complete, or an object must be reconciled.

## Complete

```python
Complete: ClassVar[RolloutMode]
```

All the planned stages are complete.

## RolledBack

```python
RolledBack: ClassVar[RolloutMode]
```

The compensation is complete.
