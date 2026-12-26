# Handle Java errors and recover a run

[Java manual](index.md) · [Shared execution design](../../../docs/design/execution-timelines.md) · [Glossary](../../../docs/glossary.rst)

A Java management call throws a typed
[BigipException](../../../java-api/io/github/bitwisecook/bigip/errors/BigipException.html)
for a binding error. Catch the subtype that your program can handle. Read
`code()` for a stable diagnostic and `delivery()` to see what the adaptor knows
about the exchange. Use `retryable()` before you repeat the same call.

## Recover after a lost commit reply

An `InDoubtException` means that the result of an admitted operation is
uncertain. Save the run ID from `run()`. Call `Adaptor.recover()` and read the
result of the same run through `Adaptor.run(id)`. Do not submit a new
transaction to resolve this outcome.

The [shared recovery scenario](../../../docs/guides/binding-workflows.md#recover-after-a-lost-reply)
shows where the reply can disappear. The Java example uses an in-memory
adaptor and checks that one native commit request reached the fixture. The
recovery reads the result and confirms the commit.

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

The blocking Java calls wait for a result. The async forms expose a
`CompletableFuture`. Cancelling that future stops the wait. Applying
`orTimeout` to it gives a `TimeoutException` if the limit expires. An admitted
run can still finish. Read the run from the transaction if the wait stopped
before you received its ID. See [Java waits and cancellation](../../../docs/design/async-calls.md#java).
