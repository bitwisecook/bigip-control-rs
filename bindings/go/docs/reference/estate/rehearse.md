# estate.RehearseEstate

[Go estate](index.md) · [Deployment guide](../../estate-deployment.md#rehearse-apply-and-rollback)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```go
func RehearseEstate(ctx context.Context, client bigip.Client, input RehearsalInput) (RehearsalResult, error)
```

`RehearsalInput` contains the manifest and the state from which the rehearsal
starts. It can also simulate these failures:

- `Reject` refuses the change to one object.
- `FailVerification` fails the check of one object after its change.
- `BlockDrain` stops the simulated drain of connections.

Set `RollbackAfterApply` to start a rollback after a deployment that succeeds.

<!-- example: source bindings/go/examples/estate/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate/estate rollback ../../../fixtures/estate/checkout-rehearsal.json)
```

The result contains `Mode`, `Failure`, `Pending`, `Writes` and the final
`Observed` state. The transaction runs in memory and does not connect to a
device.
