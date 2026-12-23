# Python application planning

[Python applications](index.md) · [Application plan protocol](../../../../protocol/docs/application-plan.md)

![Python plans the east canary before promotion at both sites.](../../../examples/canary.svg)

Pass a typed `application.Release` or a [release dictionary](release.md) to
`application.plan`. The stages, the allocations and the target identities in the plan
are Python objects.
[Complete typed planning script](../../layers.md#estate-to-application).

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

Each stage has the estate revision, the promotion flag, the traffic allocations and
the steps in dependency order. To carry out a stage and to revert it, use
[one transaction for many devices](../../adaptor.md#change-many-devices-in-one-transaction).
