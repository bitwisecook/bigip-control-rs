# Client.PreviewEstate

[Go estate](index.md) · [Estate preview protocol](../../../../protocol/docs/estate-preview.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```go
func (client Client) PreviewEstate(ctx context.Context, input EstateInput) ([]PreviewStep, error)
```

The input contains a `Manifest` and optional `ObservedObject` entries. The
result contains the steps in dependency order. Each step has the necessary
action and an optional reason. If an object has no observation, its step and the
steps that depend on it are blocked.

<!-- example: source bindings/go/examples/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate plan ../../../fixtures/estate/checkout-rehearsal.json)
```
