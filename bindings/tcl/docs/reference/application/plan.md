# Application plan

![Tcl plans an east canary followed by promotion at both sites.](../../../examples/canary.svg)

[Tcl applications](index.md) · [Protocol](../../../../protocol/docs/application-plan.md)

```tcl
$application plan release
```

Pass a [Release](release.md) object. The plan returns TclOO stage objects in
order. The target of each allocation is an ObjectId. Its `path` method gives the
qualified name, folder and partition. In this example, the first stage changes
east only. The second stage promotes the two sites.

<!-- example: source bindings/tcl/examples/orchestrator/rollout.tcl -->

```sh
make tcl
tclsh9.0 bindings/tcl/examples/orchestrator/rollout.tcl checkout.example.net 500
```
