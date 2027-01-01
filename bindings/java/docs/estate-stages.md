# Run checked estate stages in Java

[Java manual](index.md) · [Estate recovery design](../../../docs/design/estate-recovery-matrix.md) · [Errors and recovery](errors.md)

<a id="estate-stage-recovery-flow"></a>

[![Keep the stage identifier when a checked operation loses its reply.](../../../docs/design/diagrams/error-execution-sequence.svg)](../../../docs/design/execution-timelines.md#recover-an-uncertain-result)

Open [`CheckedEstate`](../../../java-api/io/github/bitwisecook/bigip/adaptor/CheckedEstate.html)
with `Adaptor.estate()`. It shares the adaptor's drivers and journal.
A stage drafts changes for named authorities in switch order. They can switch
at different times. This API opens an estate without a DNS traffic switch.
Use a journal directory to recover in another process.

## Find workload associations

The connected estate can also resolve read-only workload associations.
Pass a workload identity for its objects or an authority-qualified object
key for its workloads. Part keys retain the parent. The resolver provides
one observation per source, with revision, coverage and ambiguous candidates.

```java
import io.github.bitwisecook.bigip.adaptor.WorkloadAssociations.*;
import java.util.List;
import java.util.Optional;

// Your register says that this workload uses this pool.
var workload = new WorkloadId("registry", "checkout");
var object = new ObjectId("east-a", adaptor.device("east-a").key("ltm/pool", "/Tenant/checkout"));
var source = new Source("registry", Optional.of("r7"),
    List.of(new Match(workload, object)), Optional.empty());
try (var estate = adaptor.estate()) {
    // Ask for the objects of the workload. The library calls your function, and does not read the
    // device.
    var report = estate.workloadAssociations(workload, selected -> List.of(source));
    System.out.println(report.sources());
}
```

Return an empty list for no source coverage. Put a reason in `partialReason`
for a partial source or in `ambiguity` for a candidate match. Association
evidence grants no write authority. With
[`AsyncEstate`](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncEstate.html),
the resolver returns a cancellable future. Call `cancel` or `orTimeout`
on the original lookup future so the SDK can stop waiting for the resolver.

## Preview and prepare

Copy unsubmitted device drafts into the estate stage, then preview and inspect
the participant plans. When you accept them, call `prepare()` to prepare all
participants and stop before the durable decision. The method can make device
changes before the switch.

```java
try (var stage = estate.stage("checkout", "stage-1", List.of("east-a", "east-b"),
        AsyncEstate.FailurePolicy.HOLD)) {
    stage.use(eastDraft);
    stage.use(secondDraft);
    String stageId = stage.id();
    System.out.println(stage.preview());
    // Review the preview before calling stage.prepare().
}
```

Java's blocking API waits on the calling thread. The same operations on
[`AsyncEstate`](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncEstate.html)
return a future. Opening the estate, creating the stage and copying the drafts
are local operations in both forms.

## Commit, stop or recover

Use the prepared handle once: `commit()` records a decision and switches the
participants, and `stop()` aborts before the decision. A stopped wait can leave
a stage prepared or decided. Keep the stage ID, inspect `estate.status(id)`, and
use `estate.recover()` with the same journal to continue its established path.
Closing a handle releases it. Use `stop()` to request an abort explicitly.

## Run the fixture

Run [EstateStageTest.java](../test/adaptor/EstateStageTest.java) with the matching
Java SDK JAR and JNI library in `SDK`. Two in-process devices verify preparation
and stop, commit order, recovery without a repeated switch, and cancellation of
result delivery before a decision.

```bash
java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea \
  -Djava.library.path="$SDK" -cp "$SDK/bigip-control-0.1.0.jar" \
  bindings/java/test/adaptor/EstateStageTest.java
```
