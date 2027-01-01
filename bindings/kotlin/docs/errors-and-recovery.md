# Handle BIG-IP errors in Kotlin

The Kotlin wrapper throws the Java `BigipException` subtypes.
Use the Kotlin extensions for `code`, `errorClass` and `delivery`.
Call `retryable()` on the exception. A `PartialException` gives
per-participant outcomes. Inspect those records before another change.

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

Cancellation of the coroutine stops its wait. If `tx.run` holds an
admitted run, save its ID and use an active coroutine with the same
journal. For the case where admission may still be settling, see
[time out the wait](#time-out-the-wait-after-admission). For an
`InDoubtException`, save `error.run().orElseThrow()`.

The status call reads the journal. Await `outcome()` for the same run.
Use `stop()` to request a safe stop. Use the committed outcome's
suspending `revert()` for a checked inverse.

<a id="reopen-the-admitted-run"></a>

<!-- example-links: kotlin-recover-run -->

```kotlin
val original = adaptor.run(runId)
val recorded = original.status()
val settled = original.outcome()
```

[Delivery property](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.errors/delivery.html) ·
[Run status](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-run/status.html) ·
[Run outcome](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-run/outcome.html)

## Rehearse a lost reply

Build the [Kotlin error fixture](../test/driver/ErrorMatrix.kt) with the
class path and JNI library from the [build instructions](../README.md#build-and-test).
Set `stdlib` and `coroutines` to the Kotlin JARs. From the repository root,
run a single lost-reply case.

```sh
cp="$scratch/java:$scratch/kotlin:$stdlib:$coroutines"
kotlinc -jvm-target 21 -cp "$cp" -d "$scratch/error-example" \
  bindings/kotlin/test/driver/ErrorMatrix.kt
printf 'rest-transaction/lost-after-apply\tapply\t0\t\n' |
  java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" \
    -cp "$cp:$scratch/error-example" ErrorMatrixKt
```

The fixture applies the change once and loses the reply. It calls
`adaptor.recover()` with one unfinished run, then reads that run's outcome.
For one known run in a journal that can contain other work, reopen it by ID
and call its `outcome()`. The fixture output contains `state=in-doubt`, `recovered=committed` and
`recovered_state=committed`. It reports `sends=1` for the targeted commit
request. See the [common worked scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
for the request and its evidence. Return to the [pool workflow](core-workflow.md)
for a normal commit and inverse.

[Download the recovery fixture](../test/driver/ErrorMatrix.kt)

## Time out the wait after admission

[Cancellation](../../../docs/glossary.rst#term-Cancellation) · [Admission](../../../docs/glossary.rst#term-Admission) · [Run](../../../docs/glossary.rst#term-Run)

<a id="wait-admission-diagram"></a>

<!-- diagram: linked kotlin-wait-admission -->

![A draft is admitted before its caller waits. The journal keeps the run after the wait is cancelled.](../../diagrams/async-commit.svg)

The caller's wait and the admitted run have separate lifetimes. Before
admission, qualification can read BIG-IP. If cancellation ends the request
before admission, there is no run and no native write. An admitted run can
continue after its caller stops waiting. If the handle is missing while
admission is still settling, check again before replacing the request.

Use `submit()` to finish admission before you limit the outcome wait. Save
the request ID before admission and the run ID once admission returns. If
`submit()` is interrupted, keep the transaction and inspect its
[`run` property](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-transaction/run.html) from an active coroutine. If the handle is empty,
wait for admission to settle before deciding that the request ended.
[`Adaptor.run`](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-adaptor/run.html) takes the run ID. If you have only the request ID,
keep it with the original journal and authority configuration for
[request-ID lookup through a binding that provides it](../../../docs/design/async-calls.md#run-admission-and-caller-waits).

Call this suspending function from an active coroutine with a staged
transaction. The timeout covers the first wait on the admitted run. After
that timeout, the active outer coroutine reads and continues the same run.
Cancellation of the outer coroutine still propagates.

<a id="cancel-admitted-wait-example"></a>

<!-- example-links: kotlin-cancel-admitted-wait -->

```kotlin
import io.github.bitwisecook.bigip.kotlin.adaptor.Adaptor
import io.github.bitwisecook.bigip.kotlin.adaptor.Outcome
import io.github.bitwisecook.bigip.kotlin.adaptor.Transaction
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withTimeout

suspend fun waitForChange(tx: Transaction, adaptor: Adaptor, waitMillis: Long): Outcome {
    // Start the change, and keep the ID of its run.
    val admitted = tx.submit()
    val runId = admitted.id
    return try {
        withTimeout(waitMillis) { admitted.outcome() }
    } catch (expired: TimeoutCancellationException) {
        // The wait stopped, but the run continues. Stop here if the caller was cancelled.
        currentCoroutineContext().ensureActive()
        // Wait for the result of the same run.
        val original = adaptor.run(runId)
        println(original.status().state())
        original.outcome()
    }
}
```

The status call reads the journal without contacting BIG-IP. The outcome call
can continue the same run and contact BIG-IP. Either call can throw. Handle
its result before choosing another change.

<a id="rehearse-a-cancelled-wait"></a>

### Rehearse a cancelled wait

Run `AdaptorTestKt` from the [Kotlin build and test setup](../README.md#build-and-test).
The [native fixture tests](../test/adaptor/AdaptorTest.kt) include
`aCancellationBeforeTheAdmissionEndsTheRequest` and
`aCancellationStopsOnlyTheWait`. They verify that cancellation during
qualification leaves no run and no writes. Cancellation after admission
allows the same run to complete with one commit. The suite prints
`kotlin adaptor: ok` when its checks pass.
