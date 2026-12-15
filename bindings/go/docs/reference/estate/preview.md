# Client.PreviewEstate

[Go estate](index.md) · [Estate preview protocol](../../../../protocol/docs/estate-preview.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```go
func (client Client) PreviewEstate(ctx context.Context, input EstateInput) ([]PreviewStep, error)
```

Pass a `Manifest` and optional `ObservedObject` entries. The result is a
dependency-ordered slice with proposed actions and optional reasons.
A missing observation blocks its change and dependent changes.

<!-- example: source bindings/go/examples/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate plan ../../../fixtures/estate/checkout-rehearsal.json)
```
