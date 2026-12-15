# Client.PreviewEstateWithDrivers

[Go estate](index.md) · [Drivers](../adaptor/index.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```go
func (client Client) PreviewEstateWithDrivers(ctx context.Context, input ConnectedEstateInput) (ConnectedPreview, error)
```

Pass a `Manifest` and a map of `ReadDriver` values keyed by authority.
The result includes ordered `Steps` and `Diagnostics` for individual read
failures. An unavailable observation leaves its dependants blocked.

<!-- example: source bindings/go/examples/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate preview ../../../fixtures/estate/checkout-rehearsal.json ../../../fixtures/estate/checkout.scf)
```
