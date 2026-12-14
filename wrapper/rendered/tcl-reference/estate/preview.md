# Estate preview

[Tcl estate](index.md) · [Protocol](../../protocol/estate-preview.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../layers/estate-topology.svg)

```tcl
$estate preview manifest ?observed?
```

Pass a manifest dictionary and an optional list of observed pairs. Each
pair contains an object `id` and an `observation`. The result is a list of
dependency-ordered steps. Inspect `id`, `action`, `reason`, `requires` and
`activation` on each step. Missing observations block affected changes.

<!-- example: source wrapper/examples/tcl_plan.tcl -->

```sh
tclsh9.0 wrapper/examples/tcl_plan.tcl estate_preview docs/design/f5/examples/checkout-estate.json
```
