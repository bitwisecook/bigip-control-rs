# Python application planning

[Python applications](index.md) · [Application plan protocol](../../../protocol/application-plan.md)

![Python plans the east canary before promotion at both sites.](../../../../examples/python-canary.svg)

Pass a typed `application.Release` or a [release dictionary](release.md) to
`application.plan`. The resulting stages, allocations and target identities
are Python objects. [Complete typed planning script](../../layers.md#estate-to-application).

<!-- example: source wrapper/examples/python_estate.py -->

```sh
python3 wrapper/examples/python_estate.py release docs/design/f5/examples/checkout-two-site-release.json
```

Plan stages include
the estate revision, promotion flag, traffic allocations and dependency-ordered
steps. Use [FixtureRollout](fixture-rollout.md) to rehearse progression and
compensation.
