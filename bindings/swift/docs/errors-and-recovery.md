# Handle BIG-IP errors in Swift

Swift reports native failures as `BigipError` cases with `ErrorDetail`.
Read `code`, `errorClass`, `delivery` and `retryable` for program decisions.
A partial error has one entry for each participant in `detail.outcomes`.
A nil error for an entry records success.

[Error taxonomy](../../../docs/design/errors.md#one-taxonomy) ·
[Execution timeline](../../../docs/design/execution-timelines.md#recover-an-uncertain-result) ·
[Delivery](../../../docs/glossary.rst#term-Delivery) ·
[Journal](../../../docs/glossary.rst#term-Journal)

<a id="run-recovery-flow"></a>

<!-- diagram: linked execution-flow -->

![The worker uses the run in the journal to inspect and settle an uncertain attempt.](../../../docs/guides/execution-flow.svg)

[Admission and evidence](../../../docs/design/execution-timelines.md#admit-and-commit) ·
[How a run recovers](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

## Choose the next action

- A blocked preview requires a change to the draft, its inputs or its
  qualification. For stale evidence, load the current state and review
  the new proposal.
- After possible delivery, keep the same run ID and journal. Inspect the
  admitted attempt before you submit any replacement.
- For a partial result, inspect each participant and the recorded
  decision. Use the supported recovery for that stage before another
  change.

## Record stable diagnostics

Record the stable code, class, delivery and retry advice. Include the run or
stage ID when needed for recovery. Keep native request bodies, credentials
and secret values out of routine logs.

## Open the original run

A cancelled wait throws `CancellationError`. If `tx.run` holds an admitted
run, save its ID and continue from an active task. For the case where
admission may still be settling, see [cancel the wait](#cancel-the-wait-after-admission).
On an uncertain reply, catch `BigipError.inDoubt(let detail)` and save `detail.run`.

The status call reads the journal. `outcome()` waits for or resumes the
same run. To request a safe stop, call `stop()` on that run. Use the
committed outcome's async `revert()` for a checked inverse.

<a id="reopen-the-admitted-run"></a>

<!-- example-links: swift-recover-run -->

```swift
let original = try await adaptor.run(runID)
let recorded = try await original.status()
let settled = try await original.outcome()
```

[Error detail](../../../swift-api/documentation/bigiperrors/errordetail/index.html) ·
[Run status](../../../swift-api/documentation/bigipadaptor/run/status%28%29/index.html) ·
[Run outcome](../../../swift-api/documentation/bigipadaptor/run/outcome%28%29/index.html)

## Rehearse a lost reply

Build the [Swift error fixture](../Tests/ErrorMatrix/Sources/ErrorMatrix/main.swift)
from the repository root with the ABI library configured. Pipe a single
lost-reply case into it.

```sh
printf 'rest-transaction/lost-after-apply\tapply\t0\t\n' |
  swift run --package-path bindings/swift/Tests/ErrorMatrix ErrorMatrix
```

The fixture applies the change once and loses the reply. It calls
`adaptor.recover()` with one unfinished run, then reads that run's outcome.
For one known run in a journal that can contain other work, reopen it by ID
and call its `outcome()`. The fixture output contains `state=in-doubt`, `recovered=committed` and
`recovered_state=committed`. It reports `sends=1` for the targeted commit
request. See the [common worked scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
for the request and its evidence. Return to the [pool workflow](core-workflow.md)
for a normal commit and inverse.

[Download the recovery fixture](../Tests/ErrorMatrix/Sources/ErrorMatrix/main.swift)

## Cancel the wait after admission

[Cancellation](../../../docs/glossary.rst#term-Cancellation) · [Admission](../../../docs/glossary.rst#term-Admission) · [Run](../../../docs/glossary.rst#term-Run)

<a id="wait-admission-diagram"></a>

<!-- diagram: linked swift-wait-admission -->

![A draft is admitted before its caller waits. The journal keeps the run after the wait is cancelled.](../../diagrams/async-commit.svg)

The caller's wait and the admitted run have separate lifetimes. Before
admission, qualification can read BIG-IP. If cancellation ends the request
before admission, there is no run and no native write. An admitted run can
continue after its caller stops waiting. If the handle is missing while
admission is still settling, check again before replacing the request.

Use `submit()` to finish admission before you limit the outcome wait. Save
the request ID before admission and the run ID once admission returns. If
`submit()` is interrupted, keep the transaction and inspect its
[`run` property](../../../swift-api/documentation/bigipadaptor/transaction/run/index.html) from an active task. If the handle is empty,
wait for admission to settle before deciding that the request ended.
[`Adaptor.run`](../../../swift-api/documentation/bigipadaptor/adaptor/run%28_%3A%29/index.html) takes the run ID. If you have only the request ID,
keep it with the original journal and authority configuration for
[request-ID lookup through a binding that provides it](../../../docs/design/async-calls.md#run-admission-and-caller-waits).

Run this function from a task that stays active after it cancels the waiter.
The transaction is already staged. The function admits it, cancels the child
wait and reads the original run if the child reports cancellation.

<a id="cancel-admitted-wait-example"></a>

<!-- example-links: swift-cancel-admitted-wait -->

```swift
import BigipAdaptor

func cancelWait(_ tx: Transaction, with adaptor: Adaptor) async throws -> Outcome {
    // Start the change, and keep the ID of its run.
    let admitted = try await tx.submit()
    let runID = admitted.id
    // Wait in another task, and cancel that task.
    let waiter = Task { try await admitted.outcome() }
    waiter.cancel()

    do {
        return try await waiter.value
    } catch is CancellationError {
        // The wait stopped, but the run continues. Stop here if the caller was cancelled.
        try Task.checkCancellation()
        // Read the state of the same run from the journal, and wait for its result.
        let original = try await adaptor.run(runID)
        let recorded = try await original.status()
        print(recorded.state)
        return try await original.outcome()
    }
}
```

The status call reads the journal without contacting BIG-IP. The outcome call
can continue the same run and contact BIG-IP. Either call can throw. Handle
its result before choosing another change.

<a id="rehearse-a-cancelled-wait"></a>

### Rehearse a cancelled wait

From the repository root, use the [Swift build setup](../README.md#build)
and run the two cases in the [native fixture tests](../Tests/BigipAdaptorTests/AdaptorTests.swift).

```sh
swift test --package-path bindings/swift \
  --filter 'aCancelBeforeTheAdmissionEndsTheRequest|aCancelledTaskEndsTheWaitAndNotTheRun'
```

The first case holds a qualification read and verifies that the request ends
with no run and no writes. The second cancels after admission, recovers the
same run and verifies one commit.
