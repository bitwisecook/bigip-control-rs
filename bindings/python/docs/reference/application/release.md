# Python release and stage schema

[Python applications](index.md) · [Two-site release fixture](../../../../../fixtures/estate/checkout-two-site-release.json)
[`Scope`](../../../../../python-api/api/bigip_control.release.Scope.html#bigip_control.release.Scope) · [`TrafficStage`](../../../../../python-api/api/bigip_control.release.TrafficStage.html#bigip_control.release.TrafficStage) · [Application design](../../../../../docs/design/application-schema.md)

## Describe the before and after targets

A release describes the revisions, ingress listeners, targets and rollout strategy. Planned stages use the same site names to record exactly where blue and green receive traffic.

<a id="release-diagram"></a>

![Promote both sites directly or start with an east canary. A failed promotion restores the earlier allocation.](../../../../../docs/guides/blue-green.svg)

Pass a dictionary with `topology`, `blue_revision`, `green_revision`, `ingress` and
`rollout`. `ingress` maps each site to its listener and its blue and green targets. The
rollout strategy is `blue_green` or `canary`. For a canary, give one dictionary for
each stage, with the green weight of each ingress in basis points. A weight of 10000 is
all the traffic.

Each planned stage is a `ReleaseStage` with `number`, `promotion`, `estate_revision`,
`allocations` and `steps`. An allocation contains the ingress, and the weighted targets
before and after the change.

## Inspect a two-site stage plan

From the repository root with the Python binding installed, plan the supplied
release. This reads the fixture and prints stage allocations without opening a
network connection.

```bash
python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

[Complete planner example](plan.md#plan-the-two-site-checkout-release)
