# Python application planning

[Python applications](index.md) · [Application plan protocol](../../../protocol/application-plan.md)

![Promote both sites directly or start with an east canary. Failed promotion restores the preceding allocation.](../../../../layers/blue-green.svg)

Use the versioned planning operation with a [release dictionary](release.md).

<!-- example: source wrapper/examples/python_estate.py -->

```sh
python3 wrapper/examples/python_estate.py release docs/design/f5/examples/checkout-two-site-release.json
```

The response envelope carries either the plan or an error. Plan stages include
the estate revision, promotion flag, traffic allocations and dependency-ordered
steps. Use [FixtureRollout](fixture-rollout.md) to rehearse progression and
compensation.
