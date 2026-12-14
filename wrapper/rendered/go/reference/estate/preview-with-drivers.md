# Client.PreviewEstateWithDrivers

[Go estate](index.md) · [Drivers](../adaptor/index.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../layers/estate-topology.svg)

```go
func (client Client) PreviewEstateWithDrivers(ctx context.Context, input ConnectedEstateInput) (ConnectedPreview, error)
```

Pass a `Manifest` and a map of `ReadDriver` values keyed by authority.
The result includes ordered `Steps` and `Diagnostics` for individual read
failures. An unavailable observation leaves its dependants blocked.

<!-- example: source wrapper/examples/go/estate/main.go -->

```sh
(cd wrapper/examples/go && go run ./estate preview ../../../docs/design/f5/examples/checkout-rehearsal.json ../../../docs/design/f5/examples/checkout.scf)
```
