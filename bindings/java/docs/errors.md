# Handle Java errors and recover a run

[Java manual](index.md) · [Shared execution design](../../../docs/design/execution-timelines.md) · [Glossary](../../../docs/glossary.rst)

A Java management call throws a typed
[BigipException](../../../java-api/io/github/bitwisecook/bigip/errors/BigipException.html)
for a binding error. Catch the subtype that your program can handle. Read
`code()` for a stable diagnostic and `delivery()` to see what the adaptor knows
about the exchange. Use `retryable()` before you repeat the same call.

[Admission](../../../docs/glossary.rst#term-Admission) ·
[Delivery](../../../docs/glossary.rst#term-Delivery) ·
[In doubt](../../../docs/glossary.rst#term-In-doubt) ·
[Journal](../../../docs/glossary.rst#term-Journal)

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
`BigipFuture` extends `CompletableFuture`. Cancelling the future stops
the wait.
`orTimeout` stops it with `TimeoutException` when the limit expires.
`AsyncTransaction.run()` can return the admitted `AsyncRun`
synchronously. `AsyncRun.status()` reads its status through a
`BigipFuture<RunStatus>`. Keep that run ID when you inspect the result after a stopped wait.

[Java waits and cancellation](../../../docs/design/async-calls.md#java)
· [AsyncTransaction](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncTransaction.html)
· [AsyncRun](../../../java-api/io/github/bitwisecook/bigip/adaptor/AsyncRun.html)
