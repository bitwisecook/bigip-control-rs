# Application plan

![Green traffic goes from zero to an east canary to promotion at both sites. On refusal the previous canary allocation is restored.](../../../layers/blue-green.svg)

[Tcl applications](index.md) · [Protocol](../../protocol/application-plan.md)

```tcl
$application plan release
```

Pass a [release dictionary](release.md). The result identifies the application
and its blue and green revisions. `stages` contains ordered allocations and
estate steps. This command builds the plan in memory.

<!-- example: source wrapper/examples/tcl_plan.tcl -->

```sh
tclsh9.0 wrapper/examples/tcl_plan.tcl application_plan docs/design/f5/examples/checkout-two-site-release.json
```
