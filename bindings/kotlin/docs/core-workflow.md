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
// Look for connections from this client in route domain 7, to port 8443 of a pool member.
val query = ConnectionLookup(
    endpoints = mapOf(
        ConnectionEnd.CLIENT to EndpointMatch(
            ip = InetAddress.getByAddress(byteArrayOf(192.toByte(), 0, 2, 80)), routeDomain = 7u
        ),
        ConnectionEnd.ORIGIN to EndpointMatch(port = 8443u)
    ),
    maxRows = 200
)
// The device gives a maximum of 200 connections.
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
// Read the interval of each HTTP monitor in Common, 100 objects at a time.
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

## Read RRD history

Use the suspending RestDriver.rrdHistory with an RrdQuery for CPU, TMM
memory, throughput, or connections. Set whole-second Instant values
for the exclusive start and inclusive end, and a resolution in seconds.
The trusted REST connection must have access to the device's shell utility.

The RrdSample contains the verified member and build, the read start time,
the observed cadence where known, and decoded rows. A null reading marks
an unknown value, while 0.0 is a measured value. Cancelling the coroutine
cancels the native wait.

## Export original RRD files

Call the suspending `Device.rrdArchive` from the Kotlin adaptor with the
JVM's typed `RrdArchive` provider contract.

```kotlin
val request = RrdArchive.Request(RrdDataset.CPU, 2 * 1024 * 1024)
val archive = adaptor.device("east").rrdArchive(origin, request, provider)
val original = archive.bytes()
val evidence = archive.receipt()
```

Use the origin of the same authenticated physical appliance, including its
boot identifier. The provider opens an immutable or coordinated snapshot and
supplies a receipt after EOF. Snapshot callbacks run on a native worker,
so they can use an ordinary input stream with finite I/O deadlines.
Coroutine cancellation cancels native admission of further chunks. The worker
closes an acquired snapshot when the current callback returns.

After verifying the origin, byte limit, snapshot receipt, header and SHA-256,
the SDK returns owned bytes through a read-only JVM buffer. Choose a provider
with verified snapshot consistency for the target appliance. Use
[Read RRD history](#read-rrd-history) for sampled values.

## Inspect a REST catalogue route

Use the suspending `RestDriver.inspect` to read a route directly. Supply
unencoded path parameters in template order and unencoded query values.
The response retains its HTTP status, ordered headers and original body bytes,
including for HTTP error statuses. An SDK or transport failure raises a typed
`BigipException`.

```kotlin
import io.github.bitwisecook.bigip.driver.RestMethod

val response = rest.inspect(
    RestMethod.GET,
    "/mgmt/tm/ltm/pool",
    query = mapOf("\$select" to "fullPath,generation"),
    providers = providers,
)
println(response.status())
```

## Page a captured inventory

Capture related REST collections with `inventorySnapshot`. Each collection has
its own row limit. All captures must agree on authority and verified hardware and
software identity. Duplicate object keys fail. Use `snapshot.link(key, "default-pool")`
to follow a virtual server to its captured pool. The result uses
`InventoryLink.State` to distinguish a resolved target, an unset field, a known
absence, and insufficient evidence. A link lookup sends no device requests.

```kotlin
// Read the virtual servers and the pools one time.
rest.inventorySnapshot(listOf(
    InventoryRequest("site", "ltm/virtual", "Common", listOf("default-pool")),
    InventoryRequest("site", "ltm/pool", "Common"),
)).use { snapshot ->
    // Go through the virtual servers of the snapshot, 100 at a time.
    snapshot.scan(InventoryQuery("ltm/virtual", fields = listOf("default-pool"))).use { scan ->
        scan.page(100).use { first ->
            first.rows.forEach { println(it.key()) }
            // The cursor is there only if there are more objects.
            first.next?.let { cursor ->
                scan.page(100, cursor).use { next -> println(next.rows.size) }
            }
        }
    }
}
```

Import `InventoryQuery` from `io.github.bitwisecook.bigip.kotlin.adaptor`.
An empty field list projects identity and provenance. A null field list keeps
all observed fields. The suspend functions propagate coroutine cancellation to
the native wait.

A scan can outlive its snapshot. The scan, each page and its cursor are local.
A cursor can resume only its original scan, even if another scan shares the
same revision. Cancelling a page leaves its input cursor usable. A page owns
the returned observations and closes its continuation when the page is closed.
Check source coverage separately from page exhaustion.

## Refresh selected inventory collections

Use `RestDriver.inventorySet` to capture a fixed plan on one REST member.
Pass the affected collection scopes to `refresh` after an audit event.
Cancelling a coroutine during a native refresh wait preserves the previous
revision.

```kotlin
val pool = InventoryRequest("east-a", "ltm/pool", "Common", listOf("description"))
driver.inventorySet(listOf(pool)).use { set ->
    val scope = InventoryScope("ltm/pool", "Common")
    set.refresh(listOf(scope))
    set.snapshot().use { snapshot ->
        println(snapshot.readAt)
    }
}
```

Use `projection` to read one retained collection and its capture time
without device I/O. Snapshots and scans keep their original revision and
can outlive the set. The native connection retains the credential callbacks
for later refreshes.

## Search a pinned inventory

Use `InventorySnapshot.search` to search captured observations by name, typed
or opaque field, or IP and written route domain. Search and paging suspend
without sending another device request.

```kotlin
// Look for almost this name, and for this address in route domain 42.
val query = InventorySearch(
    criteria = listOf(
        InventorySearch.Criterion.Name("checkot", maxEdits = 1u),
        InventorySearch.Criterion.Address("192.0.2.1", domain = InventorySearch.RouteDomain.Exact(42u)),
    ),
    kind = "ltm/virtual",
    fields = listOf("destination"),
)
// The search uses the snapshot. It does not read from the device.
snapshot.search(query).use { matches ->
    matches.page(50).use { page ->
        for (row in page.rows) println(row.key())
    }
}
```

Import `InventorySearch` from `io.github.bitwisecook.bigip.kotlin.adaptor`.
Continue with `page.next` on the same scan while the owning page is open.
Consult `matches.hasCoverage` before using exhaustion to infer absence.

## Stream a verified encrypted UCS

Supply the reviewed encrypted UCS and exact REST member in an `EncryptedUcsRequest`.
Use a private `OutputStream` and pass the maximum permitted bytes. The suspend function
runs the native transfer off the coroutine dispatcher and returns an `EncryptedUcsReceipt`
after the source checks, digest verification and flush complete.

```kotlin
val request = EncryptedUcsRequest(member, software, basename, expectedBytes, sha256)
val receipt = Files.newOutputStream(privateStage).use { staging ->
    device.downloadEncryptedUcs(request, expectedBytes, staging, 2.minutes)
}
```

Publish only after a receipt and successful close. Discard staging on failure.
When coroutine cancellation stops a transfer, the SDK waits for an active write or
flush to finish before unwinding `use`.
