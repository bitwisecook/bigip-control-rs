# TrafficWeights

[Python manual](../python.md#api-reference)

The blue and green allocation of one site, expressed in basis points. 10,000 basis points equals 100 percent.

## Example

```python
import sys
from pathlib import Path
from f5orchestrator import FixtureRollout

# Pass checkout-two-site-release.json as the first argument.
rollout = FixtureRollout.from_json(Path(sys.argv[1]).read_text(encoding="utf-8"))
rollout.apply()
weight = rollout.weights("east")
assert weight.blue + weight.green == 10_000
```

## blue

```python
blue: int
```

Basis points allocated to the current blue release.

## green

```python
green: int
```

Basis points allocated to the candidate green release.
