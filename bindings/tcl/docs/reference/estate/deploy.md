# Estate deployment

[Tcl estate](index.md) · [Deployment guide](../estate-deployment.md)

![The Wide IP publishes an LTM serving path after its dependencies are ready.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate check_deployment manifest target
$estate deploy manifest target
```

Pass a `::bigip::FixtureBackend` to execute the transaction in memory, or
an authority-to-driver dictionary to use the connected deployment preflight.
`check_deployment` returns `ready` and per-object `blockers`. Deployment
rechecks the baseline and reports the final mode, writes, original failure,
and any objects still pending compensation.

This complete script builds a checkout topology, checks its baselines,
and deploys to an isolated fixture. Run it with `fixture` for success or
`fixture-rollback` to refuse the Wide IP and reverse the earlier writes.

![Tcl fixture deployment compensates earlier DNS and LTM writes after the Wide IP is refused.](../../../examples/estate.svg)

<!-- example: source bindings/tcl/examples/estate.tcl -->

```sh
tclsh9.0 bindings/tcl/examples/estate.tcl fixture
tclsh9.0 bindings/tcl/examples/estate.tcl fixture-rollback
```

For connected plans, `rest-check` reads the designated writers and reports
preflight failures. Supply the management host, username, password and
verified writer identity for both the `EAST` and `DNS` authorities. The
`rest-deploy` command returns `BIGIP deployment_blocked` while the built-in
transport has no qualified estate writer.
