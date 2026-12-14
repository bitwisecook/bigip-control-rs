# Client.RehearseEstate

[Go estate](index.md) · [Deployment guide](../../../../layers/estate-deployment.md#rehearse-apply-and-rollback)

```go
func (client Client) RehearseEstate(ctx context.Context, input RehearsalInput) (RehearsalResult, error)
```

Set the manifest and fixture observations in `RehearsalInput`.
`Reject` injects a refusal at one object and `FailVerification` injects a
verification failure. Set `RollbackAfterApply` for an explicit rollback and
`BlockDrain` to exercise the publication drain barrier.

```go
input.Reject = &input.Manifest.Publication
result, err := client.RehearseEstate(ctx, input)
```

Inspect `Mode`, `Failure`, `Pending`, `Writes` and final `Observed` state.
The transaction uses an isolated fixture.
