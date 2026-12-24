# BIG-IP Kotlin binding

[Java binding](../java/docs/index.md) · [Async calls](../../docs/design/async-calls.md#kotlin) · [Manual index](../README.md)

`bigip-control-kotlin` is a small module over the async API of the Java binding. Each
call that does I/O is a `suspend fun`. It is the one async form of Kotlin, and it does
not export the Java `AsyncAdaptor`. Views, keys, values, previews and errors are the
Java types.

```kotlin
val https = Connection.https("bigip.example:443", "admin")
val providers = Providers.inMemory()
    .credentials { _, account -> vault.password(account) }
    .secrets { lookup -> vault.get(lookup.location()) }
Adaptor.open(mapOf("east-a" to RestDriver(https)), providers).use { adaptor ->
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

The certificate of a device must come from a public certificate authority. Give
`Connection.https` a `CaCertificates.ofFile` or `CaCertificates.ofPem` of the Java
binding with your own authorities, such as that of your company. Then only those are
trusted. The first call fails with the code `bigip.transport.certificate` if the
certificate is not from them, or does not have the name or the address that you connect
to in its subject alternative name. The certificate that a new BIG-IP makes for itself
normally does not have it, so give the device its own certificate first.

## Packages

The packages have the layer names of the Java binding:

| Package | Contents |
|---|---|
| `io.github.bitwisecook.bigip.kotlin.adaptor` | `Adaptor`, `Device`, `Transaction`, `Prepared`, `Run`, `Outcome`, `Providers` and `CredentialFunction` |
| `io.github.bitwisecook.bigip.kotlin.transport` | `Connection` and `Exchange` |
| `io.github.bitwisecook.bigip.kotlin.driver` | `Driver`, `RestDriver`, `TmshDriver`, `TmctlDriver`, `ArchiveDriver` and `TmuiDriver` |
| `io.github.bitwisecook.bigip.kotlin.secret` | `SecretResolver` |
| `io.github.bitwisecook.bigip.kotlin.errors` | The fields of an error, and `errorOf` |
| `io.github.bitwisecook.bigip.kotlin.model` | The generated properties of each kind |

## Generated classes

Kotlin uses the generated Java classes, such as
`io.github.bitwisecook.bigip.model.ltm.Pool`. The generated packages
`io.github.bitwisecook.bigip.kotlin.model.ltm` and so on give a `val` for each
field of a read class, a `var` for each field of an edit class, and
`edit(target)` in a transaction block for each kind that the library can manage.
`bigip-control-generate kotlin` writes them. Do not edit them.

```kotlin
import io.github.bitwisecook.bigip.kotlin.model.ltm.*
import io.github.bitwisecook.bigip.model.ltm.Pool

val key = device.key(Pool.KIND, "/Common/web")
val pool = Pool(device.load(key).get(key).orElseThrow())
pool.loadBalancingMode                      // String?, null when it is not set
pool.members.getValue("/Common/web1:80").ratio  // Long?
device.transaction {
    val edit = edit(pool)                   // PoolEdit; no I/O
    edit.description = "checkout"
    edit.members["/Common/web1:80"].ratio = 5
    edit.clearSlowRampTime()
    commit()
}
```

- `key.part("ltm/pool/members", "/Common/web1:80")` gives the key of a part, for
  `add` and `delete`.
- A `val` is null when the field is not set or is null. A field that the load did
  not read throws `NotLoadedException`.
- A `var` of an edit takes a value that is not null: call its `clear` method to
  clear it. Its getter throws `UnsupportedOperationException`, because an edit holds
  only changes.
- `edit(key, ::PoolEdit)` edits by key. The test `test/model/KindsTest.kt` shows each call.

## Rules

- **Cancellation.** A `suspend fun` calls `await()` on the future of one wait. A
  cancellation of the coroutine, and `withTimeout`, cancel that future, and thus the
  call. Before the admission, this ends the request: the core sends no change, and
  there is no run. After the admission, the run continues: `tx.run` has it, and
  `run.outcome()` waits for it.
- **Your code.** `Exchange`, `SecretResolver` and `CredentialFunction` are
  `fun interface` types with a `suspend` function. `Connection.exchange(mine)` sends
  iControl REST through your `Exchange`. The adaptor runs each call in its own
  scope, on the dispatcher of the registration. The default is `Dispatchers.IO`. A resolver returns null if
  its store does not have the secret.
- **Steps with no inverse.** `preview().irreversible()` lists them. A commit refuses
  them with `bigip.qualify.irreversible` until `acceptIrreversible()`.
  `forbidIrreversible()` refuses them also after an accept. `Outcome` has the same
  two calls for its revert.
- **Connections and drivers.** A `Connection` is the transport to one authority:
  `https`, `ssh`, `shellOverRest`, `asmShell`, `file`, `bytes`, `fixture` or
  `exchange`. It holds no password: at each login, a driver asks the
  `credentials` function of the `Providers`. A driver takes a connection:
  `RestDriver`, `TmshDriver`, `TmctlDriver` or `ArchiveDriver`. `TmuiDriver` is only an option of a
  REST or tmsh driver. `ArchiveDriver(connection, format, passphrase)` takes an expected
  `ArchiveFormat` and the `SecretToken` of an encrypted UCS.
- **More than one driver.** A list, such as
  `listOf(TmshDriver(ssh), RestDriver(https))`, reaches one device through each
  driver in order. A live list also accepts a `TmctlDriver` for statistics.
  A write goes through the first driver that
  carries the whole change. When no driver carries it, `preview().groups()` lists the ordered groups,
  and a commit refuses them with `bigip.plan.ordered` until `acceptOrdered()`.
  `Outcome` has `acceptOrdered()` for its revert. `TmshDriver(Connection.fixture(lab))`
  gives tmsh of the fixture device. An `Observation` gives the driver of each field with
  `sourceOf(name)`, and `view.differences()` lists the fields that two drivers give
  differently.
- **Statistics.** `device.statistics(view, "ltm/virtual")` suspends while reading against a
  view loaded from that device. It returns the Java binding's JSON facet with exact numeric
  values, full object keys, and diagnostics. Use `TmctlDriver(shell)` alongside a REST or tmsh
  configuration driver to select tmctl in statistics driver order.
- **Activation.** `activation(key, "in-place")` changes a WAF policy or an access
  profile that traffic uses before the switch, with no copy, and
  `preview().inPlace()` lists it. `"copy"` stages a copy and switches to it.
- **Warnings.** `preview().warnings()` lists what the plan cannot check and the
  program should. A warning blocks nothing.
- **Ownership.** `adopt(keys, owner, actor, approval, managed, expected)` is a
  `suspend fun`. It records a `Claim` of each existing object in the journal, and
  writes nothing to the device. With `expected`, a change since that view throws
  `StaleException` with `bigip.adopt.changed`. `claims(keys)` and
  `relinquish(keys, owner, actor, approval)` read and write only the journal, so they
  do not suspend. `transaction(owner = "shop")` changes objects for that owner: a
  claim of another owner is the blocker `bigip.ownership.other`, and a commit throws
  `ConflictException`. A transaction with no owner changes only unclaimed objects.
- **Prepare.** `prepare()` locks, runs each step before the switch, and gives a
  `Prepared` with its `run` and `preview`. `commit()` sends the switch, and `stop()`
  aborts the run and gives up the locks. One of them uses the handle up: a second use
  fails with `bigip.prepare.done`. `setHoldLimit(seconds)` sets how long the handle
  waits for the program before the run aborts.
- **Errors.** A failure is an unchecked `BigipException` of the Java binding. It is
  sealed, so a `when` can be complete. `errors/Errors.kt` gives each field of the record as a
  property, such as `code`, `retryAfter` (a `kotlin.time.Duration`), `operation`,
  `target`, `device`, `source` and `attempts`, with null for an absent value.
  `RefusedException.step`, `InDoubtException.lastAttempt` and
  `PartialException.outcomes` give the fields of a subtype. `retryable()` stays a
  function: it is the one retry question. `cause` gives the error of the layer below.
  `errorOf(record)` makes the error of a record that you kept.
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
    bindings/kotlin/test/adaptor/AdaptorTest.kt
kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-kinds" \
    bindings/kotlin/test/model/KindsTest.kt
java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
    -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-test:/path/to/kotlin-stdlib.jar:$coroutines" AdaptorTestKt
```

The tests `test/adaptor/AdaptorTest.kt` and `test/model/KindsTest.kt` show each call. Run
`KindsTestKt` with the classpath of `kotlin-kinds` in place of `kotlin-test`.
`test/errors/ErrorsTest.kt` reads the shared table of error fixtures through
`bindings/tests/test_errors.py kotlin`. `test/driver/ErrorMatrix.kt` fails an exchange in each
way for `bindings/tests/test_error_matrix.py kotlin`.

`make bundle` builds the module as `bigip-control-*-kotlin.jar`. See
[Install from a bundle](../../docs/build-bindings.md#install-from-a-bundle).
