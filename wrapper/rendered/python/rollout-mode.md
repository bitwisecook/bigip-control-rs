# RolloutMode

[Python manual](../python.md#api-reference)

The current direction or terminal state of the rollout.

## Example

```python
import sys
from pathlib import Path
from f5orchestrator import FixtureRollout, RolloutMode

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

Continue applying a planned stage.

## Rollback

```python
Rollback: ClassVar[RolloutMode]
```

Compensation is in progress or needs reconciliation.

## Complete

```python
Complete: ClassVar[RolloutMode]
```

The planned release stages have completed.

## RolledBack

```python
RolledBack: ClassVar[RolloutMode]
```

The requested compensation completed.
