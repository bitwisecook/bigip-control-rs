# Estate preview

[Tcl estate](index.md) · [Protocol](../../../../protocol/docs/estate-preview.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate preview manifest ?observed?
```

Pass a manifest dictionary and an optional list of observed pairs. Each pair has
an object `id` and an `observation`. The result is a list of steps in dependency
order. Each step has `id`, `action`, `reason`, `requires` and `activation`. A
missing observation blocks the changes that depend on it.

<!-- example: source bindings/tcl/examples/estate/plan.tcl -->

```sh
tclsh9.0 bindings/tcl/examples/estate/plan.tcl estate_preview fixtures/estate/checkout-estate.json
```
