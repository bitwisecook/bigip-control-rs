# BIG-IP Kotlin binding

[Java binding](../java/docs/index.md) · [Async calls](../../docs/design/async-calls.md#kotlin) · [Manual index](../README.md)

`bigip-control-kotlin` is a small module over the async API of the Java binding. Each
call that does I/O is a `suspend fun`. It is the one async form of Kotlin, and it does
not export the Java `AsyncAdaptor`. Views, keys, values, previews and errors are the
Java types.

```kotlin
Adaptor.open(mapOf("east-a" to Profile.driver(driver, verifiesTls = true)),
             Providers.inMemory().secrets { lookup -> vault.get(lookup.location()) }).use { adaptor ->
    val device = adaptor.device("east-a")
    val pool = device.key("ltm/pool", "/Common/web")
    val view = device.load(pool)                    // suspend; no I/O after the load
    val outcome = device.transaction("change-1") {  // a suspend block; an exception discards the draft
        set(pool, listOf("members", "/Common/web1:80", "ratio"), 5L)
        load()
        preview().changes().forEach(::println)      // no I/O
        commit()
    }
    outcome.revert()
}
```

## Rules

- **Cancellation.** A `suspend fun` calls `await()` on the future of one wait. A
  cancellation of the coroutine, and `withTimeout`, cancel that future, and thus the
  call. Before the admission, this ends the request: the core sends no change, and
  there is no run. After the admission, the run continues: `tx.run` has it, and
  `run.outcome()` waits for it.
- **Your code.** `Driver` and `SecretResolver` are `fun interface` types with a
  `suspend` function. The adaptor runs each call in its own scope, on the dispatcher
  of the registration. The default is `Dispatchers.IO`. A resolver returns null if
  its store does not have the secret.
- **Errors.** A failure is an unchecked `BigipException` of the Java binding. It is
  sealed, so a `when` can be complete.
- **Null.** A Kotlin type says if a value can be null, such as `Transaction.run` and
  `Outcome.attempt`. A Java record gives an empty `Optional`.
- **Streams.** The native library has no scan and no progress stream yet, so the module
  has no `Flow` yet.

## Build and test

The module needs the Java classes and JNI library of the binding, Java 21 and
kotlinx-coroutines-core. The test runs against the fixture device, and needs no
device.

```sh
python3 tools/java_binding.py "$scratch/java" "$scratch/jni" target/debug/libbigip_control_c.a
coroutines=/path/to/kotlinx-coroutines-core-jvm.jar
kotlinc -jvm-target 21 -cp "$scratch/java:$coroutines" -d "$scratch/kotlin" bindings/kotlin/src
kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-test" \
    bindings/kotlin/test/FrontTest.kt
java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
    -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-test:/path/to/kotlin-stdlib.jar:$coroutines" FrontTestKt
```

The test `test/FrontTest.kt` shows each call.
