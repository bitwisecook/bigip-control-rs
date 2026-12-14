# Client.Observe

[Go adaptor](index.md)

```go
func (client Client) Observe(ctx context.Context, input ObserveInput) (ObserveResult, error)
```

Set `ObserveInput.Driver`, `ID` and `Fields` to choose a driver, managed
object and projection. `Writer` optionally checks the connected writer.
The result holds that writer, when known, and an `Observation` with its state,
revision and kind-specific values. Check the state before reading `Value`.
Process and protocol failures are returned as errors.

```go
result, err := (bigip.Client{}).Observe(ctx, bigip.ObserveInput{
    Driver: bigip.ReadDriver{Kind: bigip.ArchiveDriver, Format: "scf", Path: "checkout.scf"},
    ID: bigip.ObjectID{Authority: "east", Partition: "Common",
        Kind: bigip.VirtualKind, Name: "/Common/checkout"},
    Fields: []string{"destination", "pool"},
})
```

[ReadDriver source](../../../../go/estate.go) · [ObjectID and Observation source](../../../../go/planning.go)
