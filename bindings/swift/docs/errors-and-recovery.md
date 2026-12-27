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

## Open the original run

A cancelled task throws `CancellationError`. Before admission, the
request ends and `tx.run` stays nil. After admission, save the ID from
`tx.run` and continue from a task that is still active. On an uncertain
reply, catch `BigipError.inDoubt(let detail)` and save `detail.run`.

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

The fixture applies the change once and loses the reply. Its output
contains `state=in-doubt`, `recovered=committed` and
`recovered_state=committed`. It reports `sends=1` for the targeted commit
request. See the [common worked scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
for the request and its evidence. Return to the [pool workflow](core-workflow.md)
for a normal commit and inverse.

[Download the recovery fixture](../Tests/ErrorMatrix/Sources/ErrorMatrix/main.swift)
