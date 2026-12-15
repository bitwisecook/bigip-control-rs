# Application plan

![Tcl plans an east canary followed by promotion at both sites.](../../../examples/canary.svg)

[Tcl applications](index.md) · [Protocol](../../../../protocol/docs/application-plan.md)

```tcl
$application plan release
```

Pass a [Release](release.md) object. The plan returns ordered TclOO stage
objects. Each allocation's target returns an ObjectId. Use its `path` method
to read the qualified name, folder and partition. The first stage changes
east only. The second stage promotes both sites.

<!-- example: source bindings/tcl/examples/rollout.tcl -->

```sh
make tcl
tclsh9.0 bindings/tcl/examples/rollout.tcl checkout.example.net 500
```
