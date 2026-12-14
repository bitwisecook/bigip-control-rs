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

Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`.

<!-- example: observe Go -->

[ReadDriver source](../../../../go/estate.go) · [ObjectID and Observation source](../../../../go/planning.go)
