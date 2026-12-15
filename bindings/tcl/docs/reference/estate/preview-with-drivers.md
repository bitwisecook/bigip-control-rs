# Estate preview_with_drivers

[Tcl estate](index.md) · [Driver reference](../adaptor/index.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate preview_with_drivers manifest drivers
```

Pass a manifest and a `drivers` dictionary keyed by manifest authority.
The result dictionary contains `steps` and `diagnostics`. A failed read
preserves the error and blocks dependent steps.

<!-- example: source bindings/tcl/examples/estate.tcl -->

```sh
tclsh9.0 bindings/tcl/examples/estate.tcl scf fixtures/estate/checkout.scf
```
