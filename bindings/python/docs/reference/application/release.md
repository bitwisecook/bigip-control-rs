# Python release and stage schema

[Python applications](index.md) · [Two-site release fixture](../../../../../fixtures/estate/checkout-two-site-release.json)

![Promote both sites directly or start with an east canary. Failed promotion restores the preceding allocation.](../../../../../docs/guides/blue-green.svg)

Pass a dictionary with `topology`, `blue_revision`, `green_revision`,
`ingress` and `rollout`. Ingress maps each site to its listener and blue
and green targets. The rollout strategy is `blue_green` or `canary`.
For canary, include stage dictionaries with green weights in basis points
per ingress. A weight of 10000 represents all of the traffic.

Plan-stage dictionaries contain `stage`, `promotion`, `estate_revision`,
`allocations` and `steps`. An allocation contains the ingress plus the
before and after weighted targets.
