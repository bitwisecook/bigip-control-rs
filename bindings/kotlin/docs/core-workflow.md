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

## Page a captured inventory

Capture related REST collections with `inventorySnapshot`. Each collection has
its own row limit. All captures must agree on authority and verified hardware and
software identity. Duplicate object keys fail. Use `snapshot.link(key, "default-pool")`
to follow a virtual server to its captured pool. The result uses
`InventoryLink.State` to distinguish a resolved target, an unset field, a known
absence, and insufficient evidence. A link lookup sends no device requests.

```kotlin
rest.inventorySnapshot(listOf(
    InventoryRequest("site", "ltm/virtual", "Common", listOf("default-pool")),
    InventoryRequest("site", "ltm/pool", "Common"),
)).use { snapshot ->
    snapshot.scan(InventoryQuery("ltm/virtual", fields = listOf("default-pool"))).use { scan ->
        scan.page(100).use { first ->
            first.rows.forEach { println(it.key()) }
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

## Search a pinned inventory

Use `InventorySnapshot.search` to search captured observations by name, typed
or opaque field, or IP and written route domain. Search and paging suspend
without sending another device request.

```kotlin
val query = InventorySearch(
    criteria = listOf(
        InventorySearch.Criterion.Name("checkot", maxEdits = 1u),
        InventorySearch.Criterion.Address("192.0.2.1", domain = InventorySearch.RouteDomain.Exact(42u)),
    ),
    kind = "ltm/virtual",
    fields = listOf("destination"),
)
snapshot.search(query).use { matches ->
    matches.page(50).use { page ->
        for (row in page.rows) println(row.key())
    }
}
```

Import `InventorySearch` from `io.github.bitwisecook.bigip.kotlin.adaptor`.
Continue with `page.next` on the same scan while the owning page is open.
Consult `matches.hasCoverage` before using exhaustion to infer absence.
