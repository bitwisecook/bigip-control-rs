# Estate preview

[Tcl estate](index.md) · [Protocol](../../../../protocol/docs/estate-preview.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate preview manifest ?observed?
```

Pass a manifest dictionary and an optional list of observed pairs. Each
pair contains an object `id` and an `observation`. The result is a list of
dependency-ordered steps. Inspect `id`, `action`, `reason`, `requires` and
`activation` on each step. Missing observations block affected changes.

<!-- example: source bindings/tcl/examples/plan.tcl -->

```sh
tclsh9.0 bindings/tcl/examples/plan.tcl estate_preview fixtures/estate/checkout-estate.json
```
