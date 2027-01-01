# Run checked estate stages in Kotlin

[Kotlin manual](../README.md) · [Plan a release and preview an estate](application-and-estate.md) · [Estate recovery design](../../../docs/design/estate-recovery-matrix.md)

<a id="estate-stage-recovery-flow"></a>

[![Keep the stage identifier when a checked operation loses its reply.](../../../docs/design/diagrams/error-execution-sequence.svg)](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

Open [`CheckedEstate`](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-checked-estate/index.html)
with `adaptor.estate()`. The estate shares the adaptor's drivers and journal.
Name the authorities in switch order. They can switch at different times.
This API opens an estate without a DNS traffic switch.

## Find workload associations

Use the connected estate to find the objects for a workload or the workloads
associated with an authority-qualified object. The resolver suspends in the
caller's coroutine scope and returns one observation for each source.

```kotlin
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.Match
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.ObjectId
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.Source
import io.github.bitwisecook.bigip.kotlin.adaptor.WorkloadAssociations.WorkloadId
import kotlinx.coroutines.withTimeout

// Your register says that this workload uses this pool.
val workload = WorkloadId("registry", "checkout")
val objectId = ObjectId("east", adaptor.device("east").key("ltm/pool", "/Tenant/checkout"))
val source = Source("registry", listOf(Match(workload, objectId)), revision = "r7")
adaptor.estate().use { estate ->
    // Ask for the objects of the workload. The library calls your function, and does not read the
    // device.
    val report = withTimeout(1_000) {
        estate.workloadAssociations(workload) { selected ->
            check(selected == workload)
            listOf(source)
        }
    }
    println(report.sources)
}
```

Pass `objectId` for the reverse lookup and return only matches for that
object. Use `partialReason` for incomplete coverage, `ambiguity` for a
candidate, and an empty list for no source coverage. Cancelling the call
cancels the resolver coroutine. The resulting evidence grants no write authority.

## Preview and prepare

Creating an estate stage and copying unsubmitted device drafts into it are
synchronous local operations. Call `preview()` from a coroutine to read the
participants and review the plan. Call `prepare()` after the review. Preparation
can change device configuration and stops before the durable commit decision.

```kotlin
estate.stage("checkout", "stage-1", listOf("east")).use { stage ->
    stage.use(eastDraft)
    println(stage.preview())
    // Review the preview before calling stage.prepare().
}
```

## Commit, stop or recover

Call `commit()` on the prepared stage to record the decision and switch the
participants. Call `stop()` before the decision to abort. Both calls suspend.
Cancelling the coroutine can stop delivery of the result while the stage
remains prepared or decided. Keep the stage ID. Inspect `estate.status(id)` and
use `estate.recover()` with the same journal. Use a directory journal if a second
process must recover the stage.

## Run the fixture

[EstateStageTest.kt](../test/adaptor/EstateStageTest.kt) prepares and stops a
stage on an in-process device, then verifies that its member ratio remains 2.
Set `SDK` to the directory of the matching SDK JARs and JNI library, and
`COROUTINES` to `kotlinx-coroutines-core-jvm.jar` from your Kotlin installation.

```bash
cp="$SDK/bigip-control-0.1.0.jar:$SDK/bigip-control-0.1.0-kotlin.jar:$COROUTINES"
kotlinc -jvm-target 21 -include-runtime -cp "$cp" -d estate-stage-fixture.jar \
  bindings/kotlin/test/adaptor/EstateStageTest.kt
java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$SDK" \
  -cp "$cp:estate-stage-fixture.jar" EstateStageTestKt
```
