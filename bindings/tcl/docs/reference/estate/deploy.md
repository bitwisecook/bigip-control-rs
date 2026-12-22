# Estate deployment

[Tcl estate](index.md) · [Deployment guide](../estate-deployment.md)

![The wide IP publishes an LTM serving path after its dependencies are ready.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate check_deployment manifest backend
$estate deploy manifest backend
```

The backend is a `::bigip::FixtureBackend`, which runs the transaction in memory. To compare a
manifest with connected devices, use [`preview_with_drivers`](preview-with-drivers.md).

`check_deployment` returns `ready` and the `blockers` of each object. `deploy`
examines the baseline again. It reports the final mode, the writes, the original
failure, and the objects that still have a compensation to do.

This script builds a checkout topology, examines its baselines and deploys to an
isolated fixture. Run it with `fixture` for a successful deployment. Run it with
`fixture-rollback` to refuse the wide IP and reverse the earlier writes.

![Tcl fixture deployment compensates earlier DNS and LTM writes after the wide IP is refused.](../../../examples/estate.svg)

<!-- example: source bindings/tcl/examples/estate/estate.tcl -->

```sh
tclsh9.0 bindings/tcl/examples/estate/estate.tcl fixture
tclsh9.0 bindings/tcl/examples/estate/estate.tcl fixture-rollback
```
