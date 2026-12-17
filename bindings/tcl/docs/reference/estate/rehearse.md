# Estate rehearse

[Tcl estate](index.md) · [Deployment guide](../estate-deployment.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate rehearse fixture
```

Supply a `manifest` and the `observed` baselines of the fixture. These fields
are optional:

- `reject` names the object whose write the fixture refuses.
- `fail_verification` names the object whose readback or readiness test fails.
- `rollback_after_apply` restores the baseline after a successful apply.
- `block_drain` keeps the dependencies in place at the simulated drain barrier.

The response contains the transaction `mode`, an optional `failure`, the
`pending` objects, the `writes` and the final `observed` states. A rehearsal
uses only the isolated fixture.

<!-- example: source bindings/tcl/examples/estate/plan.tcl -->

```sh
fixture=$(mktemp)
trap 'rm -f "$fixture"' EXIT
jq '.reject = .manifest.publication' fixtures/estate/checkout-rehearsal.json > "$fixture"
tclsh9.0 bindings/tcl/examples/estate/plan.tcl estate_rehearse "$fixture"
```
