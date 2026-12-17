# estate.PreviewEstateWithDrivers

[Go estate](index.md) · [Drivers](../adaptor/index.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```go
func PreviewEstateWithDrivers(ctx context.Context, client bigip.Client, input ConnectedEstateInput) (ConnectedPreview, error)
```

The input contains a `Manifest` and a map from each authority name to its
`transport.ReadDriver`. The result contains `Steps` in dependency order, and
`Diagnostics` for the reads that failed. If a driver cannot connect or a read fails, the steps
that depend on it are blocked.

No driver reports an owner or proves that an object does not exist. Thus an
object that differs, or that is not there, gives `blocked` and not `update` or
`create`.

<!-- example: source bindings/go/examples/estate/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate/estate preview ../../../fixtures/estate/checkout-rehearsal.json ../../../fixtures/estate/checkout.scf)
```
