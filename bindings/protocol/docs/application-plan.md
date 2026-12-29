# application_plan

[Protocol reference](README.md)

## Input

The manifest of an application release, with `topology`, `blue_revision`,
`green_revision`, `ingress` and `rollout`. The manifest gives the authorities, the
topology, and the blue and green targets at each site. The strategy of the rollout
is `blue_green` or `canary`.

## Output

The name of the application, the names of the blue and green revisions, and the
`stages` in order.

- Each stage has `stage`, `promotion`, `estate_revision`, `allocations` and `steps`.
- `allocations` has one entry for each site. Each entry has an `ingress` ID, and
  `before` and `after` arrays of `target` and `basis_points`.
- Each step has an `id`, `requires` and `activation`.

This operation only shows the changes. To carry out a stage and revert it, use an
estate transaction, as in the
[Python example](../../python/docs/stack-examples.md#commit-and-revert-a-canary-on-simulated-devices).

## Example

From the repository root, put the [two-site checkout release](../../../fixtures/estate/checkout-two-site-release.json) in a request.

```sh
jq '{version:1, operation:"application_plan", input:.}'   fixtures/estate/checkout-two-site-release.json |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin | jq '.result.stages[] | {stage, promotion, allocations}'
```
