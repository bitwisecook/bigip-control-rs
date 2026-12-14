# Client.PreviewEstateWithDrivers

[Go estate](index.md) · [Drivers](../adaptor/index.md)

```go
func (client Client) PreviewEstateWithDrivers(ctx context.Context, input ConnectedEstateInput) (ConnectedPreview, error)
```

Pass a `Manifest` and a map of `ReadDriver` values keyed by authority.
The result includes ordered `Steps` and `Diagnostics` for individual read
failures. An unavailable observation leaves its dependants blocked.

```go
preview, err := client.PreviewEstateWithDrivers(ctx, bigip.ConnectedEstateInput{
    Manifest: manifest,
    Drivers: map[string]bigip.ReadDriver{"east": east, "dns": dns},
})
```
