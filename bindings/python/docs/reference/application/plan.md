# Python application planning

[Python applications](index.md) · [Application plan protocol](../../../../protocol/docs/application-plan.md)

![Python plans the east canary before promotion at both sites.](../../../examples/canary.svg)

Pass a typed `application.Release` or a [release dictionary](release.md) to
`application.plan`. The resulting stages, allocations and target identities
are Python objects. [Complete typed planning script](../../layers.md#estate-to-application).

<!-- example: source bindings/python/examples/estate.py -->

```sh
python3 bindings/python/examples/estate.py release fixtures/estate/checkout-two-site-release.json
```

Plan stages include
the estate revision, promotion flag, traffic allocations and dependency-ordered
steps. Use [FixtureRollout](fixture-rollout.md) to rehearse progression and
compensation.
