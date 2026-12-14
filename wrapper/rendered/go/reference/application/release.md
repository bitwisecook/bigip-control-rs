# Go release and stage types

[Go applications](index.md) · [Go planning types](../../../../go/planning.go)

![Promote both sites directly or start with an east canary. Failed promotion restores the preceding allocation.](../../../../layers/blue-green.svg)

`Release` holds the topology, blue and green revisions, ingress map and
rollout strategy. Use `BlueGreen` for a full cutover or `Canary` with
stage maps of green weights per ingress.

`Stage` reports its number, promotion status, estate revision,
`Allocations` and dependency-ordered `Steps`. An `Allocation` contains
the ingress and before/after `WeightedTarget` slices. Basis-point weights
use `uint16`; 10000 represents all of the traffic.

[Two-site release fixture](../../../../../docs/design/f5/examples/checkout-two-site-release.json)
