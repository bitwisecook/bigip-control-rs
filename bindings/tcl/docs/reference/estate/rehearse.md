# Estate rehearse

[Tcl estate](index.md) · [Deployment guide](../estate-deployment.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate rehearse fixture
```

Supply a `manifest` and the fixture's `observed` baselines. Optional
`reject` and `fail_verification` identify objects where the fixture should
fail. Set `rollback_after_apply` to restore the baseline after apply.
Set `block_drain` to leave dependencies protected at the simulated drain barrier.

The response contains the transaction `mode`, optional `failure`,
`pending` objects, a `writes` trace, and the final `observed` states.
Rehearsal uses an isolated fixture.

<!-- example: source bindings/tcl/examples/plan.tcl -->

```sh
fixture=$(mktemp)
trap 'rm -f "$fixture"' EXIT
jq '.reject = .manifest.publication' fixtures/estate/checkout-rehearsal.json > "$fixture"
tclsh9.0 bindings/tcl/examples/plan.tcl estate_rehearse "$fixture"
```
