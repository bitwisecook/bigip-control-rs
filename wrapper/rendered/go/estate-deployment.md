# Preview and rehearse an LTM and GTM deployment in Go

[Go manual](../go.md) · [Estate deployment guide](../../layers/estate-deployment.md)

## Preview with real observations

```go
var input bigip.RehearsalInput
if err := json.Unmarshal(fixtureJSON, &input); err != nil {
    return err
}
client := bigip.Client{}
preview, err := client.PreviewEstateWithDrivers(ctx, bigip.ConnectedEstateInput{
    Manifest: input.Manifest,
    Drivers: map[string]bigip.ReadDriver{
        "east": {Kind: bigip.ArchiveDriver, Format: "scf", Path: "docs/design/f5/examples/checkout.scf"},
    },
})
if err != nil {
    return err
}
fmt.Println(preview.Steps, preview.Diagnostics)
```

Only the east authority is connected in this example. The plan blocks DNS publication.

## Rehearse apply and rollback

Rehearsal exercises the local fixture. To rehearse rollback, use the Wide IP
as the rejected object and inspect the resulting transaction mode.

```go
input.Reject = &input.Manifest.Publication
result, err := client.RehearseEstate(ctx, input)
if err != nil {
    return err
}
fmt.Println(result.Mode, result.Pending)
```
