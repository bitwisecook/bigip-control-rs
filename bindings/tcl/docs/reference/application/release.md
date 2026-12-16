# Tcl release and stage schema

[Tcl applications](index.md) · [Two-site release fixture](../../../../../fixtures/estate/checkout-two-site-release.json)

![Promote both sites directly or start with an east canary. A failed promotion restores the previous allocation.](../../../../../docs/guides/blue-green.svg)

A release dictionary contains `topology`, `blue_revision`, `green_revision`,
`ingress` and `rollout`. The topology is an estate manifest. Each ingress
entry names a site listener and its blue and green targets. The rollout
strategy is `blue_green` or `canary`. For `canary`, supply the stages in order.
Each stage is a dictionary that gives each ingress its green weight in basis
points.

A planned stage contains `stage`, `promotion`, `estate_revision`,
`allocations` and `steps`. An allocation has its ingress, and the target weights
before and after the stage. A weight of 10000 is all of the traffic.
