# Handle Java errors and recover a run

[Java manual](index.md) · [Shared execution design](../../../docs/design/execution-timelines.md) · [Glossary](../../../docs/glossary.rst)

A Java management call throws a typed
[BigipException](../../../java-api/io/github/bitwisecook/bigip/errors/BigipException.html)
for a binding error. Catch the subtype that your program can handle. Read
`code()` for a stable diagnostic and `delivery()` to see what the adaptor knows
about the exchange. For a settled failure, use `retryable()` before
repeating the same call. For an uncertain commit, keep and inspect the
admitted run.

[Admission](../../../docs/glossary.rst#term-Admission) ·
[Delivery](../../../docs/glossary.rst#term-Delivery) ·
[In doubt](../../../docs/glossary.rst#term-In-doubt) ·
[Journal](../../../docs/glossary.rst#term-Journal)

## Inspect a preview before admission

Read [Preview.ready](../../../java-api/io/github/bitwisecook/bigip/adaptor/Preview.html#ready())
before deciding how to continue. An unread baseline can give `ready() == false`
with an empty blocker list. Read the requirements in
[Preview.json](../../../java-api/io/github/bitwisecook/bigip/adaptor/Preview.html#json()),
load the required baseline, then preview again. When a loaded preview gives
typed blockers, inspect each [BigipException.code](../../../java-api/io/github/bitwisecook/bigip/errors/BigipException.html#code())
and correct the draft or its evidence before you submit it. A ready preview
permits you to continue to qualification, where the adaptor can read fresh
device evidence.

[Preview](../../../docs/glossary.rst#term-Preview) ·
[Admission](../../../docs/glossary.rst#term-Admission) ·
[Preview and qualification](../../../docs/design/execution-timelines.md#preview-and-qualification)

<a id="java-preview-error-states"></a>

<!-- diagram: linked java-preview-error-states -->

![An unread or blocked draft requires evidence or correction before admission. Only an admitted run can reach an uncertain outcome.](../../../docs/design/diagrams/error-execution-state.svg)

<a id="java-preview-decision-example"></a>

<!-- example-links: java-preview-decisions -->

```java
var preview = tx.preview();
if (!preview.ready()) {
    for (var blocker : preview.blockers()) {
        System.out.println(blocker.code());
    }
}
```

With the [checked pool example](../examples/adaptor/BigipCheckedChange.java)
compiled as shown in [Getting Started](getting-started.md#set-the-sdk-location),
run the preview-only case. It first loads a missing baseline, then inspects
a separate draft whose pool cannot use the requested activation mode.

```sh
run_java BigipCheckedChange --preview-decisions
```

```text
Before load: ready false, blockers 0
After load: ready true
Blocked preview: bigip.activation.kind
Native writes: 0
```

## Record stable diagnostics

Record the stable code, class, delivery and retry advice. Include the run or
stage ID when needed for recovery. Keep native request bodies, credentials
and secret values out of routine logs.

## Recover after a lost commit reply

An [InDoubtException](../../../java-api/io/github/bitwisecook/bigip/errors/InDoubtException.html)
reports uncertainty after admission. Save the ID from `error.run()`.
`Adaptor.run(id)` reopens the existing run in the same journal.
`Run.status()` reads the recorded state without contacting BIG-IP.
`Run.outcome()` can contact BIG-IP to continue that run. If it is still in
doubt, keep the ID and journal. `Run.stop()` asks for a safe stop and cannot
undo a change that reached BIG-IP. `Adaptor.recover()` can advance every
unsettled run. Use the named run to recover one change.

<a id="java-execution-flow"></a>

<!-- diagram: linked java-named-run-flow -->

![After admission, the saved run ID finds one run. Status reads the journal, outcome can continue the run, and stop asks for a safe end.](../../diagrams/durable-run.svg)

<a id="reopen-the-named-java-run"></a>

<!-- example-links: java-named-run -->

```java
var run = adaptor.run(runId);
var before = run.status();
var result = run.outcome();
System.out.println(before.state() + " " + result.committed());
```

With the fixture and the ID from its catch block, this excerpt prints
`in-doubt true`. The [shared recovery scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
shows where the reply disappears. The complete Java program verifies
one commit request inside the fixture.

[Adaptor.run](../../../java-api/io/github/bitwisecook/bigip/adaptor/Adaptor.html#run(java.lang.String))
· [Run.status](../../../java-api/io/github/bitwisecook/bigip/adaptor/Run.html#status())
· [Run.outcome](../../../java-api/io/github/bitwisecook/bigip/adaptor/Run.html#outcome())
· [Same-run recovery contract](../../../docs/design/async-calls.md#recovering-an-admitted-run)

[Download the full Java example](../examples/adaptor/BigipRecoverReply.java).

<!-- example: source bindings/java/examples/adaptor/BigipRecoverReply.java -->

Save the source as `BigipRecoverReply.java`. Use the Java package and its
native library from the same SDK release. From the extracted SDK directory,
compile and run the file:

```sh
javac -cp packages/bigip-control-0.1.0.jar BigipRecoverReply.java
java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
    -cp packages/bigip-control-0.1.0.jar:. BigipRecoverReply
```

```text
Commit reply: maybe-delivered
Recovered: committed
Commit requests: 1
```

## Handle a stopped wait

Blocking methods wait on the caller thread. An interrupt leaves the
interrupt flag set and throws `CancellationException`. After admission,
`Transaction.run()` can still return the `Run`.

An `AsyncTransaction.commit()` call returns `BigipFuture<AsyncOutcome>`.
`cancel` or `orTimeout` ends the caller's wait. Before admission, that stop
also ends the request without a device mutation. After admission, inspect
the original transaction with
[AsyncTransaction.run](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncTransaction.html#run()).
It returns the optional admitted handle synchronously.
[AsyncRun.status](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncRun.html#status())
reads the journal through a `BigipFuture<RunStatus>`. Save that run ID for
outcome or recovery. A timeout reports `TimeoutException` for the wait.

[Java waits and cancellation](../../../docs/design/async-calls.md#java)
· [AsyncTransaction](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncTransaction.html)
· [AsyncRun](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncRun.html)
