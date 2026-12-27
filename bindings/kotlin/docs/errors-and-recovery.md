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

## Open the original run

Cancellation of the coroutine stops its wait. Before admission, the
request ends and `tx.run` stays null. After admission, save the ID from
`tx.run` and use an active coroutine with the same journal. For an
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

The fixture applies the change once and loses the reply. Its output
contains `state=in-doubt`, `recovered=committed` and
`recovered_state=committed`. It reports `sends=1` for the targeted commit
request. See the [common worked scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
for the request and its evidence. Return to the [pool workflow](core-workflow.md)
for a normal commit and inverse.

[Download the recovery fixture](../test/driver/ErrorMatrix.kt)
