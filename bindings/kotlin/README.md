# BIG-IP Kotlin binding

[Java binding](../java/docs/index.md) · [Async calls](../../docs/design/async-calls.md#kotlin) · [Manual index](../README.md)

`bigip-control-kotlin` is a small module over the async API of the Java binding. Each
call that does I/O is a `suspend fun`. It is the one async form of Kotlin, and it does
not export the Java `AsyncAdaptor`. Views, keys, values, previews and errors are the
Java types.

```kotlin
// Connect to the device with HTTPS. The connection does not contain the password.
val https = Connection.https("bigip.example:443", "admin")

// These functions give the password and the other secrets when the library needs them.
val providers = Providers.inMemory()
    .credentials { _, account -> vault.password(account) }
    .secrets { lookup -> vault.get(lookup.location()) }

Adaptor.open(mapOf("east-a" to RestDriver(https)), providers).use { adaptor ->
    val device = adaptor.device("east-a")

    // Read one pool. The coroutine suspends here. The view then does no I/O.
    val pool = ref<Pool>("/Common/web")
    val view = device.load(pool)
    println(view.get<Pool>("/Common/web").loadBalancingMode)

    // Change the ratio of one member. An exception in the block discards the change.
    val outcome = device.transaction("change-1") {
        edit(pool) { members["web1:80"].ratio = 5 }

        // Read the current state, and show the changes before you send them.
        load()
        preview().changes().forEach(::println)
        commit()
    }

    // Set the ratio back to its old value.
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
| `io.github.bitwisecook.bigip.kotlin.driver` | `Driver`, `RestDriver`, `TmshDriver`, `TmctlDriver`, `ArchiveDriver`, `CachedDriver`, `DriverList` and `TmuiDriver` |
| `io.github.bitwisecook.bigip.kotlin.secret` | `SecretResolver` |
| `io.github.bitwisecook.bigip.kotlin.errors` | The fields of an error, and `errorOf` |
| `io.github.bitwisecook.bigip.kotlin.model` | `get`, `find`, `all`, `ref` and `ofType`, and the generated properties of each kind |

## Objects and links

Each kind of object has a class, such as `Virtual`, `Pool` and `FileSslCert`. They are the
classes of the Java binding. The generated packages, such as
`io.github.bitwisecook.bigip.kotlin.model.ltm`, give them Kotlin properties: a value of the
correct type, or null if the field is not set. Only `device.load` reads from the device.

The example
[`BigipCertificatePath.kt`](examples/adaptor/BigipCertificatePath.kt) goes from a virtual
server to the certificate and the key of its client SSL profiles. It shows the serial number,
and compares the two. This is its main part:

```kotlin
import io.github.bitwisecook.bigip.kotlin.model.*
import io.github.bitwisecook.bigip.kotlin.model.ltm.*
import io.github.bitwisecook.bigip.kotlin.model.sys.*
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSsl
import io.github.bitwisecook.bigip.model.ltm.Virtual

// Load the virtual servers and all the objects on the two paths.
val view = device.load(
    Virtual::class,
    follow = listOf("profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"),
)

// Use only the client SSL profiles, because they hold the certificates for clients.
for (profile in view.get<Virtual>("/Shop/checkout").profiles.ofType<ProfileClientSsl>()) {
    for (entry in profile.certKeyChain.values) {
        // A null shows that the profile does not have a certificate or a key.
        val certificate = entry.cert ?: continue
        val key = entry.key ?: continue

        // Compare the public key of the certificate with the public key of the key.
        println("${certificate.serialNumber} ${certificate.matches(key)}")
    }
}
```

| Call | Result |
|---|---|
| `view.get<Virtual>(name)` | The object of a name. `NotFoundException` if the device does not have it |
| `view.find<Virtual>(name)` | The same, or null if the device does not have it |
| `view.all<Virtual>()` | Each object of a class. An empty list is a proof that the device has none |
| `ref<Virtual>(name)` | The name of an object. It needs no view, and the object does not have to exist |

`load` takes classes, names from `ref`, keys or `LoadOptions`. The paths of `follow` have the
catalogue names of the fields. A followed link reads every object of the target's kind.

### Values

The types are those of the [Java binding](../java/docs/index.md#values), with these
differences:

| Java type | Kotlin type |
|---|---|
| `Optional<String>`, `Optional<Pool>` and so on | `String?`, `Pool?` |
| `OptionalLong` | `Long?` |
| `Optional<java.time.Instant>` | `kotlin.time.Instant?` |

A null always means that the field is not set on the device. A value that the view does not
have is an exception, such as `NotLoadedException` for a field that the load did not read.

### Links and parts

- `server.defaultPool` follows the link, and `server.defaultPoolLink` is the link itself. It
  has the `name` of the target, `isLoaded` and `error`.
- A field with many links is a `Links`, which is a `List`. `ofType<ProfileClientSsl>()`
  selects one class. `links` gives each link with its state, and `names` gives only the names.
- The parts of an object, such as the members of a pool, are a `Map` by name. `parent` gives
  the object of a part. `server.profilesEntries` gives the profiles with their settings.
- `certificate.usedBy.users` gives the objects with a link to the certificate. If
  `usedBy.complete` is false, the load did not read every kind that can have such a link.
- Each object is a `BigipObject`, thus a `when` with `is Pool` selects a kind. It must have an
  `else`, because a later version can have more kinds.

### Changes

```kotlin
device.transaction {
    edit(pool) {
        // Set some fields. The compiler makes sure that each value has the correct type.
        description = "checkout"
        serviceDownAction = Pool.ServiceDownAction.RESET

        // Give one field its default.
        clearSlowRampTime()

        // Change one member, and remove one. A name without a partition is in the partition
        // of the pool.
        members["web1:80"].ratio = 5
        members.remove("web2:80")
    }

    // Set the pool of a virtual server. A name is sufficient, and an object is also correct.
    edit(server) { defaultPool = ref<Pool>("/Common/web") }

    // Send all the changes in one transaction of the device.
    commit()
}
```

`edit` also returns the edit. An edit holds only changes, thus the compiler refuses to read a
property of it: read the object of the view. A property of an edit does not take null: call
its `clear` method. A secret field takes a `SecretToken`. `add(ref<Pool>(name), fields)`
creates an object, and `delete(pool)` deletes one.

`bigip-control-generate kotlin` writes the generated packages. Do not edit them. The tests
`test/model/LinksTest.kt` and `test/model/KindsTest.kt` show each call.

## Use a cache and a list of drivers

A cache and a list are drivers too, so they nest in any order:

| Tree | Use |
| --- | --- |
| `DriverList(rest, tmsh)` | A read uses the first driver that answers. The next driver gives the fields that the first does not give, and answers if a request to the first was not sent. A write goes through the first driver that can carry it. |
| `CachedDriver(driver, maxAge = 5.minutes)` | `device.load` and `device.names` can give an answer that the cache kept. |
| `DriverList(CachedDriver(rest, age), tmsh)` | Only the answers of iControl REST are kept. |
| `CachedDriver(DriverList(rest, tmsh), age)` | The joined answers are kept. |

[`BigipCachedDrivers.kt`](examples/adaptor/BigipCachedDrivers.kt) puts a cache in front of a
list, and shows the pools of a device from the cache and then from the device. In short:

```kotlin
// Keep the answers of the two drivers for a maximum of five minutes.
val driver = CachedDriver(DriverList(rest, tmsh), maxAge = 5.minutes)

Adaptor.open(mapOf("site" to driver), providers).use { adaptor ->
    val device = adaptor.device("site")

    // This load can use the cache. The time of the data is in the view.
    val view = device.load(Pool::class)
    println(view.readAt)

    // Let the device answer when the age of the data is important.
    val fresh = device.load(Pool::class, maxAge = Duration.ZERO)
}
```

- **A cache is your choice.** Without one, nothing is kept. You give the maximum age, and
  the memory if 64 MiB is not right. The data is in memory only, and secret values are not
  in it.
- **A write never uses a cache.** A transaction, its readback, an adoption and a recovery
  read from the device. Each write, file transfer and ConfigSync push of this adaptor
  empties the caches of all its devices. While a write runs or is in doubt, the caches of
  its device give nothing.
- **A cache does not see a change by another program,** such as the Configuration utility
  or a ConfigSync that starts on a peer. Give `load` a shorter
  `maxAge`, or `Duration.ZERO` for an answer of the device. `device.clearCaches` empties the
  caches.
- **A view can have answers of different ages.** `view.readAt` gives the time of the oldest one.
- **An archive does not go into a cache.** The driver opens the file one time, so open a
  new adaptor for a file that changed.
- **All drivers of a list must reach one device.** The list compares the version, the build
  and the base MAC before it uses a second driver, and before each write. If they are
  different, the code is `bigip.device.identity-changed`. If the account of a driver cannot
  see the base MAC, that driver cannot write in a list. The code is
  `bigip.device.identity-unknown`.
- **Each driver has a name,** such as `rest` or `tmsh`, and the journal keeps the name for
  each change. Give a second driver of the same type a name with `name =`. A recovery uses
  the driver with that name. A cache and a list have no name.

## Deploy an AS3 tenant or an application of FAST

`device.as3Workload` plans one tenant of an AS3 declaration as a transaction. The
declaration is JSON text. AS3 owns the full partition of the tenant, and deletes each
object that is there and not in the declaration. Call `compare` before the preview:
only a comparison on the device shows what AS3 changes.

```kotlin
// Make a transaction for the tenant. This step does not use the device.
device.as3Workload(declaration, "Shop", owner = "example-shop").use { change ->
    // Compare the tenant with the device, and show each object that AS3 makes, changes or deletes.
    change.compare()
    change.tenantReviews().flatMap { it.changes() }.forEach(::println)
}
```

For FAST, `device.fastRender` renders a template, and `device.fastWorkload` plans the
application. AS3 deploys it with the other applications of the tenant. The
[example](examples/adaptor/BigipAs3Tenant.kt) has all the steps. The
[guide](../../docs/guides/managed-appliance.md) has the rules for secrets, a
lost reply and an undo. A deployment needs a lab record for the exact versions of
AS3 and of BIG-IP.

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
- **Null.** A Kotlin type says if a value can be null, such as `Transaction.run`,
  `Outcome.attempt` and each property of an object. Other Java records, such as `Preview`,
  give an empty `Optional`.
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
kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-links" \
    bindings/kotlin/test/model/LinksTest.kt
java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
    -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-test:/path/to/kotlin-stdlib.jar:$coroutines" AdaptorTestKt
```

The tests `test/adaptor/AdaptorTest.kt` and `test/model/KindsTest.kt` show each call. Run
`KindsTestKt` with the classpath of `kotlin-kinds` in place of `kotlin-test`, and `LinksTestKt`
with that of `kotlin-links` and the argument `fixtures/tls-path/backup.ucs`.
`test/errors/ErrorsTest.kt` reads the shared table of error fixtures through
`bindings/tests/test_errors.py kotlin`. `test/driver/ErrorMatrix.kt` fails an exchange in each
way for `bindings/tests/test_error_matrix.py kotlin`.

`make bundle` builds the module as `bigip-control-*-kotlin.jar`. See
[Install from a bundle](../../docs/build-bindings.md#install-from-a-bundle).
