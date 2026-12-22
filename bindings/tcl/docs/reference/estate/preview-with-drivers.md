# Estate preview_with_drivers

[Tcl estate](index.md) · [Driver reference](../adaptor/index.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```tcl
$estate preview_with_drivers manifest drivers ?-providers providers? ?-timeout ms?
```

Pass a manifest and a `drivers` dictionary. The keys of `drivers` are the
authorities of the manifest, and each value is a driver. The `credentials` command of the
providers gives the password of each connection. The result contains `steps` and `diagnostics`. If a
driver cannot connect or a read fails, `diagnostics` contains the error and the
preview blocks the dependent steps.

Each `ReadDiagnostic` includes the stable `code`, `message`, `class`, and
`delivery` from the shared error taxonomy.

No driver reports an owner or proves that an object does not exist. Thus an
object that differs, or that is not there, gives `blocked` and not `update` or
`create`.

<!-- example: source bindings/tcl/examples/estate/estate.tcl -->

```sh
tclsh9.0 bindings/tcl/examples/estate/estate.tcl scf fixtures/estate/checkout.scf
```
