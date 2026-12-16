# Python release and stage schema

[Python applications](index.md) · [Two-site release fixture](../../../../../fixtures/estate/checkout-two-site-release.json)

![Promote both sites directly or start with an east canary. A failed promotion restores the earlier allocation.](../../../../../docs/guides/blue-green.svg)

Pass a dictionary with `topology`, `blue_revision`, `green_revision`, `ingress` and
`rollout`. `ingress` maps each site to its listener and its blue and green targets. The
rollout strategy is `blue_green` or `canary`. For a canary, give one dictionary for
each stage, with the green weight of each ingress in basis points. A weight of 10000 is
all the traffic.

Each planned stage is a `ReleaseStage` with `number`, `promotion`, `estate_revision`,
`allocations` and `steps`. An allocation contains the ingress, and the weighted targets
before and after the change.
