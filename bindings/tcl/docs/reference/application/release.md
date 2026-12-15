# Tcl release and stage schema

[Tcl applications](index.md) · [Two-site release fixture](../../../../../fixtures/estate/checkout-two-site-release.json)

![Promote both sites directly or start with an east canary. Failed promotion restores the preceding allocation.](../../../../../docs/guides/blue-green.svg)

A release dictionary contains `topology`, `blue_revision`, `green_revision`,
`ingress` and `rollout`. The topology is an estate manifest. Each ingress
entry names a site listener and its blue and green targets. The rollout
strategy is `blue_green` or `canary`. For canary, provide ordered stage
dictionaries containing green weights in basis points for every ingress.

A planned stage contains `stage`, `promotion`, `estate_revision`,
`allocations` and `steps`. An allocation identifies its ingress and before
and after target weights. A weight of 10000 represents all of the traffic.
