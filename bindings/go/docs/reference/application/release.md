# Go release and stage types

[Go applications](index.md) · [Go application types](../../../application/application.go)

![Promote both sites directly or start with an east canary. Failed promotion restores the earlier allocation.](../../../../../docs/guides/blue-green.svg)

`Release` contains the topology, the blue and green revisions, the ingress map
and the rollout strategy. `BlueGreen` moves all the traffic in one stage.
`Canary` has a list of stages. Each stage is a map from an ingress to its green
weight.

`Stage` contains its number, its revision of the estate, its `Allocations` and
its `Steps` in dependency order. It also shows if the stage completes the change
to green. An `Allocation` contains the ingress and the `WeightedTarget` slices
before and after the stage. A weight is a `uint16` in basis points, where 10000
is all the traffic.

[Two-site release fixture](../../../../../fixtures/estate/checkout-two-site-release.json)
