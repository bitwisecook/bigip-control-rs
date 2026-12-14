# Client.RehearseEstate

[Go estate](index.md) · [Deployment guide](../../estate-deployment.md#rehearse-apply-and-rollback)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../layers/estate-topology.svg)

```go
func (client Client) RehearseEstate(ctx context.Context, input RehearsalInput) (RehearsalResult, error)
```

Set the manifest and fixture observations in `RehearsalInput`.
`Reject` injects a refusal at one object and `FailVerification` injects a
verification failure. Set `RollbackAfterApply` for an explicit rollback and
`BlockDrain` to exercise the publication drain barrier.

[Complete script and inputs](../../estate-deployment.md)

Inspect `Mode`, `Failure`, `Pending`, `Writes` and final `Observed` state.
The transaction uses an isolated fixture.
