# adaptor.Observe

[Go adaptor](index.md)

```go
func Observe(ctx context.Context, client bigip.Client, input ObserveInput) (ObserveResult, error)
```

Set `ObserveInput.Driver`, `ID` and `Fields` to select a driver, an object and
the fields to read. If `Writer` is set, the driver must be connected to that
device.

The result contains the writer, if it is known, and an `Observation`. The
observation has a state, a revision and the values of the fields. Examine the
state before you read `Value`. Failures of the process and of the protocol
return errors.

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

<!-- example: observe Go -->

[Observe source](../../../adaptor/adaptor.go) · [ReadDriver source](../../../transport/transport.go) · [ObjectID and Observation source](../../../model/identity.go)
