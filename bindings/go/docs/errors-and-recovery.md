# Handle BIG-IP errors in Go

Use the [native adaptor](../../../go-api/adaptor/native/Adaptor.html#Run)
for typed device work. The native methods are synchronous for their caller.
They accept a `context.Context` where a wait can end. Inspect the returned
error with `errors.Is` and `errors.As`.

[Execution sequence and state](../../../docs/design/execution-timelines.md) ·
[Error taxonomy](../../../docs/design/errors.md#one-taxonomy) ·
[Delivery](../../../docs/glossary.rst#term-Delivery) ·
[Journal](../../../docs/glossary.rst#term-Journal)

<a id="checked-run-context"></a>

<!-- diagram: linked execution-flow -->

![Host and journal authorise a scoped operation. Device evidence comes back to the caller.](../../../docs/guides/execution-flow.svg)

[Admission and commit](../../../docs/design/execution-timelines.md#admit-and-commit) ·
[Recovery and evidence](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

## Choose the next action

Handle a preview blocker before admission. For a stale refusal, read the
baseline again and review the new proposal. For a possible delivery without
a verified outcome, keep the same run identity and resolve its attempt.
For a partial stage, inspect each participant and the recorded decision.
Use the [shared delivery rules](../../../docs/design/errors.md#what-starts-a-second-try)
to interpret a transport result.

## Record stable diagnostics

Record the stable code, class, delivery and retry advice. Include the run or
stage ID when needed for recovery. Keep native request bodies, credentials
and secret values out of routine logs.

## Inspect or continue a run

Use `errors.As` with `*bigip.InDoubtError` or `*bigip.PartialError`. Keep
`InDoubtError.Run`; use `PartialError.Outcomes()` to inspect each item.
An item with a nil error succeeded. `bigip.Retryable(err)` tells whether
the same call may retry. A context that ends after admission stops the wait. Use
`errors.As` with `*native.WaitError` to inspect that failure. Keep the
admitted run ID from the transaction or structured error.

Reopen with `Adaptor.Run(ctx, id)`. `Run.Status(ctx)` reads the journal.
`Run.Outcome(ctx)` continues the existing run or returns its outcome.
`Run.Stop(ctx)` requests a safe stop. Use `Outcome.Revert(ctx)` for a
checked inverse.

<a id="go-record-run-identity"></a>

```go
var uncertain *bigip.InDoubtError
if errors.As(err, &uncertain) {
    runID := uncertain.Run
    // Record runID with the authority and its journal identity.
    log.Print(runID)
}
```

[Run](../../../go-api/adaptor/native/Run.html#Status) ·
[Structured error](../../../go-api/Error.html)

## Rehearse a refused publication

Build the Go SDK and install the bridge as described in the
[build guide](../../../docs/build-bindings.md). From the repository root,
run the [complete fixture example](../examples/estate/estate/main.go).

```sh
(cd bindings/go/examples &&
  go run ./estate/estate rollback ../../../fixtures/estate/checkout-rehearsal.json)
```

The example injects a refusal at publication. It verifies
`rolled_back` with no pending steps.

[Download the source](../examples/estate/estate/main.go) ·
[Download the fixture](../../../fixtures/estate/checkout-rehearsal.json)

<a id="complete-estate-example"></a>

<details>
<summary>Complete Go example</summary>

<!-- example: source bindings/go/examples/estate/estate/main.go -->

</details>
