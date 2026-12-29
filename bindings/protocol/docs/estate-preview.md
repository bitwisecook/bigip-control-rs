# estate_preview

[Protocol reference](README.md)

## Input

An object with a `manifest`. It can also have an `observed` array, in which each
entry has an `id` and an `observation`:

- The ID is a key with `authority`, `kind` and `name`. The kind is in catalogue
  form, such as `ltm/pool`. The partition is the first folder of the name.
- The `state` of the observation is `unknown`, `absent`, `versioned_absent` or
  `present`.
- `versioned_absent` must have a `revision`. `absent` has no revision, so its
  step is `blocked`. To plan a `create`, use `versioned_absent`.
- `present` has `revision`, `owner` (a string or null), `value` and `restorable`.

Do not give two observations for one ID. An object with no observation is unknown.

## Output

The steps in order of dependency. Each step has `id`, `requires`, `activation`,
`action` and `reason`. An action is `create`, `update`, `already_satisfied` or
`blocked`. A reason is a string or null.

## Example

From the repository root, put the [estate input fixture](../../../fixtures/estate/checkout-estate.json) in a request.

```sh
jq '{version:1, operation:"estate_preview", input:.}'   fixtures/estate/checkout-estate.json |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin | jq '.result[] | {id, action, reason}'
```
