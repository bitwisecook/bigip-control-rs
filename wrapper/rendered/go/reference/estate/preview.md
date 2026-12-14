# Client.PreviewEstate

[Go estate](index.md) · [Estate preview protocol](../../../protocol/estate-preview.md)

```go
func (client Client) PreviewEstate(ctx context.Context, input EstateInput) ([]PreviewStep, error)
```

Pass a `Manifest` and optional `ObservedObject` entries. The result is a
dependency-ordered slice with proposed actions and optional reasons.
A missing observation blocks its change and dependent changes.

```go
steps, err := client.PreviewEstate(ctx, bigip.EstateInput{
    Manifest: manifest,
    Observed: observed,
})
```
