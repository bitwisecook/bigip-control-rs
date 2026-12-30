# Read and change pool members in Kotlin

Open a Kotlin `Adaptor` synchronously. Loading an object or baseline,
committing and reverting use suspending calls. Get a device handle, draft
an edit, read a view or inspect a preview synchronously. Some journal
operations, including `claims` and `relinquish`, are also synchronous.
The view, keys and preview are Java binding values.

[Adaptor design](../../../docs/design/api/adaptor.md) ·
[Observation](../../../docs/glossary.rst#term-Observation) ·
[View](../../../docs/glossary.rst#term-View) ·
[Run](../../../docs/glossary.rst#term-Run)

<a id="core-observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An adaptor loads evidence into a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

[Read evidence](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Checked execution](../../../docs/design/execution-timelines.md#admit-and-commit)

## Read a pool member

The example creates an in-memory pool with two members at ratios 2 and 1.
Read the first member into a view. The view keeps that snapshot while the
transaction changes the fixture. The example verifies this by reading the
old member again after commit.

<a id="read-pool-ratio"></a>

```kotlin
val view = device.load(key)
val pool = view.get<Pool>(poolName)
val before = pool.members[first]?.ratio
```

## Load and review a change

Draft the change to ratio 5. The draft does not write to the device.

<a id="preview-pool-ratio"></a>

<!-- example-links: kotlin-pool-preview -->

```kotlin
tx.load()
val proposal = tx.preview()
check(proposal.ready() && proposal.changes().size == 1 && tx.run == null)
```

Load the [baseline](../../../docs/glossary.rst#term-Baseline) before you
inspect the [preview](../../../docs/glossary.rst#term-Preview).
The example requires one ready change and no admitted run. It then
commits, verifies ratio 5 and reads the committed status from the run.
The checked inverse returns the ratio to 2. The neighbour stays at 1.
See [Errors and recovery](errors-and-recovery.md) for stale and uncertain
results.

[Open the adaptor](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-adaptor/-companion/open.html) ·
[Load a view](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-device/load.html) ·
[Read a preview](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-transaction/preview.html)

## Run the fixture

Build the Java classes, JNI library and Kotlin binding as in the
[build instructions](../README.md#build-and-test). Set `stdlib` and
`coroutines` to the corresponding Kotlin JARs. Run from the repository root.

```sh
cp="$scratch/java:$scratch/kotlin:$stdlib:$coroutines"
kotlinc -jvm-target 21 -cp "$cp" -d "$scratch/core-example" \
  bindings/kotlin/examples/adaptor/BigipCheckedChange.kt
java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" \
  -cp "$cp:$scratch/core-example" BigipCheckedChangeKt
```

Expected output

```text
preview: ratio 2 -> 5
commit: ratio 5, run committed
revert: ratio 2, neighbour ratio 1
```

[Download the complete example](../examples/adaptor/BigipCheckedChange.kt)

<a id="complete-pool-fixture"></a>

<details>
<summary>Complete Kotlin example</summary>

<!-- example: source bindings/kotlin/examples/adaptor/BigipCheckedChange.kt -->

</details>


## Look up connections across both legs

Call the suspending `RestDriver.lookupConnections` with a scoped query. Supply
a `UInt` route domain when matching an IP in that domain. Rows keep nullable
ports and addresses on the origin leg and `ULong` traffic counters.

```kotlin
val query = ConnectionLookup(
    endpoints = mapOf(
        ConnectionEnd.CLIENT to EndpointMatch(
            ip = InetAddress.getByAddress(byteArrayOf(192.toByte(), 0, 2, 80)), routeDomain = 7u
        ),
        ConnectionEnd.ORIGIN to EndpointMatch(port = 8443u)
    ),
    maxRows = 200
)
val sample = driver.lookupConnections(query)
```

Each row must match every selector. A reply that cannot prove the lookup scope
throws `IntegrityException`. Cancelling the coroutine ends the native wait.

[Shared connection evidence](../../protocol/docs/connection-sample.md#find-a-flow-across-both-legs) ·
[Kotlin lookup reference](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.driver/-rest-driver/lookup-connections.html)

## Count scoped persistence records

Call the suspending `Device.persistenceCount` on a protected tmsh driver.
Select a client, node or exact pool member. An explicit `%0` is part of the scope.

```kotlin
val query = PersistenceQuery.PoolMember("/Tenant/App/web", Address.parse("2001:db8::1%0"), 8443u)
val count = device.persistenceCount(query)
```

The observation includes the physical member, running build, query,
host read time and a `ULong` count. Cancel the coroutine to end the native
wait. [Shared persistence contract](../../protocol/docs/connection-sample.md#count-scoped-persistence-records)

[Kotlin persistence reference](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-device/persistence-count.html)

## Project a running REST collection

Use the suspending read on a native REST driver.

```kotlin
val inventory = driver.inventory(
    InventoryRequest(
        authority = "site",
        kind = "ltm/monitor/http",
        partition = "Common",
        fields = listOf("interval"),
        pageSize = 100,
        maxRows = 1000,
    ),
    providers,
)
```

The copied rows have typed fields and object generations. The result records
the physical member, software version, build and capture time. Coroutine
cancellation ends the native wait. Use the rows for discovery and obtain
fresh adaptor evidence for checked changes.

## Read audit and LTM log evidence

Bind a reader to the verified member and a native log file provided by your
transport. Pass ordered chunks of up to 16 KiB with the host's receipt time.

```kotlin
val origin = LogOrigin(LogSource.LTM, authority, member, version, build)
val batch = LogReader(origin).use { it.push(bytes, receivedAt) }
```

Import `LogOrigin`, `LogReader` and `LogSource` from
`io.github.bitwisecook.bigip.kotlin.adaptor`. The copied batch stays
available after `use` closes the reader. Use its hints to scope a fresh
observation. Call `interrupted(receivedAt)` when the transport loses
continuity, reconcile that source, and resume at a known record boundary.
