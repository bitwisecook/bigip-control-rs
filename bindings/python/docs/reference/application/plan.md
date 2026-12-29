# Python application planning

[Python applications](index.md) · [Application plan protocol](../../../../protocol/docs/application-plan.md)
[`TrafficStage`](../../../../../python-api/api/bigip_control.release.TrafficStage.html#bigip_control.release.TrafficStage) · [Application design](../../../../../docs/design/application-schema.md)

## Compile a release without applying it

Planning translates a release and rollout strategy into ordered transitions. It reads the supplied topology and does not start a device [run](../../../../../docs/glossary.rst#term-Run).

<a id="plan-diagram"></a>

![Python plans the east canary before promotion at both sites.](../../../examples/canary.svg)

Pass a typed `application.Release` or a [release dictionary](release.md) to
`application.plan`. The stages, the allocations and the target identities in the plan
are Python objects.
[Complete typed planning script](../../layers.md#estate-to-application).

## Plan the two-site checkout release

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

Each stage has the estate revision, the promotion flag, the traffic allocations and
the steps in dependency order. To carry out a stage and to revert it, use
[one transaction for many devices](../../adaptor.md#change-many-devices-in-one-transaction).
