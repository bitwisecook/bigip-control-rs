# Python application planning

[Python applications](index.md) · [Application plan protocol](../../../protocol/application-plan.md)

Use the versioned planning operation with a [release dictionary](release.md).

```python
from f5orchestrator import invoke

response = invoke("application_plan", release)
stages = response["result"]["stages"]
```

The response envelope carries either the plan or an error. Plan stages include
the estate revision, promotion flag, traffic allocations and dependency-ordered
steps. Use [FixtureRollout](fixture-rollout.md) to rehearse progression and
compensation.
