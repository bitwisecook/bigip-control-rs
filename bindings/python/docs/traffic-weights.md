# TrafficWeights

[Python manual](index.md#api-reference)

The blue and green allocation of one site in basis points. 10,000 basis points are 100 percent of the traffic.

## Example

```python
import sys
from pathlib import Path
from bigip_control import FixtureRollout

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

Basis points of the blue release.

## green

```python
green: int
```

Basis points of the green release.
