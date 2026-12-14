# Client.PreviewEstate

[Go estate](index.md) · [Estate preview protocol](../../../protocol/estate-preview.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../layers/estate-topology.svg)

```go
func (client Client) PreviewEstate(ctx context.Context, input EstateInput) ([]PreviewStep, error)
```

Pass a `Manifest` and optional `ObservedObject` entries. The result is a
dependency-ordered slice with proposed actions and optional reasons.
A missing observation blocks its change and dependent changes.

<!-- example: source wrapper/examples/go/estate/main.go -->

```sh
(cd wrapper/examples/go && go run ./estate plan ../../../docs/design/f5/examples/checkout-rehearsal.json)
```
