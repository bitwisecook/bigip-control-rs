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
the same call may retry. Cancellation or a deadline after admission ends
the caller's wait. The run can continue. Use `errors.As` with
`*native.WaitError` and `errors.Is` with `context.Canceled` or
`context.DeadlineExceeded`. Its `Run` field can be empty if the wait ends
before the caller gets an admitted run ID. Keep the recorded ID when available.

Reopen with `Adaptor.Run(ctx, id)`. `Run.Status(ctx)` reads the journal
without contacting BIG-IP. `Run.Outcome(ctx)` returns a recorded outcome or
continues that run. It can contact BIG-IP to verify or complete work. Use
`Adaptor.Recover(ctx)` for recovery across all unfinished runs in the adaptor's
journal. `Run.Stop(ctx)` requests a safe stop. Use `Outcome.Revert(ctx)` for a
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

## Find the admitted run

Keep the request ID before admission. [Submit](../../../go-api/adaptor/native/Transaction.html#Submit)
returns a run. [Commit](../../../go-api/adaptor/native/Transaction.html#Commit)
also waits for its outcome. After a deadline or cancellation, use the run
ID from [WaitError](../../../go-api/adaptor/native/WaitError.html) or get
the admitted handle from [Transaction.Run](../../../go-api/adaptor/native/Transaction.html#Run).
When you still have only the request ID, call
[Adaptor.RunForRequest](../../../go-api/adaptor/native/Adaptor.html#RunForRequest)
on the same journal. This lookup uses the request ID alone. It does not
compare edits. Use the same authority setup if another process reopens the
journal. Use a fresh context for the lookup and the wait.

<a id="go-resume-original-run"></a>

```go
// Find the run by the request ID that you gave to the transaction.
original, err := adaptor.RunForRequest(ctx, requestID)
if err != nil {
    return err
}
defer original.Close()

// Read the device to get the result. This does not send the change again.
outcome, err := original.Outcome(ctx)
if err != nil {
    return err
}
defer outcome.Close()
```

### Read a run status

[Run.Status](../../../go-api/adaptor/native/Run.html#Status) reads a
[snapshot](../../../go-api/adaptor/native/RunStatus.html) of the journal.
Keep its ID and inspect [State](../../../go-api/adaptor/native/RunStatus.html#State)
with [Cause](../../../go-api/adaptor/native/RunStatus.html#Cause). A recorded
`in-doubt` state needs recovery evidence from the original run.
`committed` records a commit by this run. `satisfied` records that the
desired values were already present. The
[Attempts](../../../go-api/adaptor/native/RunStatus.html#Attempts)
count describes the journal. Use the exchange log to count native sends.

[Run.Stop](../../../go-api/adaptor/native/Run.html#Stop) requests a safe
stop. Check the returned state. After possible submission it can still
report `in-doubt`. Use [Run.Outcome](../../../go-api/adaptor/native/Run.html#Outcome)
to resolve that same run with a fresh context.

### Rehearse a lost commit reply

Use Go 1.26 or later, a C compiler and the native Go SDK for the same
platform and release as the manual. The [build guide](../../../docs/build-bindings.md)
explains the cgo requirement. If you have the release's Go proxy archive,
unpack it and extract the versioned module ZIP from its `@v` directory.
Set `BIGIP_GO_SDK` to the SDK module directory that contains `go.mod` and
`adaptor/native/libbigip-control.a`. The SDK includes the native headers.

<a id="go-lost-commit-reply-fixture"></a>

From the repository or unpacked manual root, run the fixture in that SDK
module. The command uses the available local Go toolchain and module files.

```sh
fixture="$PWD/bindings/go/internal/test/errormatrix/main.go"
printf 'rest-transaction/lost-after-apply\tapply\t0\t\n' |
  CGO_ENABLED=1 GOWORK=off GOPROXY=off GOTOOLCHAIN=local \
    go -C "$BIGIP_GO_SDK" run "$fixture"
```

The fixture applies the write and drops the reply. It uses `Adaptor.Recover`
with one unfinished run, then reads that run's outcome. Check for
`maybe-delivered`, `applied=true`, `state=in-doubt`, `recovered=committed`,
`recovered_state=committed` and `sends=1`. The send count covers the target
commit request. Recovery verifies the change without sending it again.
No device or credentials are required.

[Download the recovery fixture](../internal/test/errormatrix/main.go) ·
[Resolve an uncertain result](../../../docs/design/execution-timelines.md#recover-an-uncertain-result) ·
[In doubt](../../../docs/glossary.rst#term-In-doubt)

<a id="go-complete-recovery-fixture"></a>

<details>
<summary>Complete Go recovery fixture</summary>

<!-- example: source bindings/go/internal/test/errormatrix/main.go -->

</details>

## Rehearse a refused publication

Build the native Go SDK as described in the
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
