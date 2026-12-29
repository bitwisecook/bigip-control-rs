# Plan a release and preview an estate in Kotlin

[Kotlin manual](../README.md) · [Application rollout](../../../docs/guides/application.md) · [Estate definition](../../../docs/design/estate-definition.md) · [Kotlin waits](../../../docs/design/async-calls.md#kotlin)

| To do this | Call |
| --- | --- |
| Calculate the rollout stages and intended traffic weights from a release document | [`Application.plan`](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.application/-application/plan.html), synchronous and offline |
| Compare an estate manifest with the observations of its authorities | [`Estate.preview`](../../../kotlin-api/bigip-kotlin/io.github.bitwisecook.bigip.kotlin.adaptor/-estate/preview.html), suspending and read-only |

<a id="estate-topology-diagram"></a>

[![An estate maps a DNS entry point to regional application listeners.](../../../docs/guides/estate-topology.svg)](../../../docs/design/estate-definition.md#map-dns-publication-to-the-ha-listener)

## Plan a release

Pass the bytes of a UTF-8 release document to `Application.plan`. The plan gives the
canary and promotion stages, traffic allocations in basis points, and the objects that
each step needs first. An invalid document throws `IllegalArgumentException`.

```kotlin
val plan = Application.plan(releaseBytes)
val canary = plan.stages().first()
val east = canary.allocations().first { it.site() == "east" }
println(east.after().map { it.basisPoints() })
```

With the [two-site release](../../../fixtures/estate/checkout-two-site-release.json), expect
`[9500, 500]`: the canary allocates 5% of east traffic to green. The plan describes the
intended allocation. It reads no devices or traffic counters.

## Preview an estate

Give `Estate.preview` the bytes of the estate manifest and one driver per authority.
The authority keys come from the manifest. Use an archive driver for saved configuration
or a configured device driver to read a device.

```kotlin
val archive = ArchiveDriver(Connection.file(snapshotPath), format = ArchiveFormat.SCF)
val preview = Estate.preview(manifestBytes, mapOf("east" to archive))
val blocked = preview.steps().filter { it.action() == PreviewAction.BLOCKED }
println(blocked.map { it.`object`().authority() }.distinct())
```

This suspending call uses the I/O dispatcher. Keep the driver handles open until it
returns or throws. Cancelling the coroutine discards the result. A driver read already
in progress can continue until it returns. This call admits no run.

In this fixture the east archive supplies the listener, pool and profile. Expect
`[dns]` for the blocked authority. No driver supplies the DNS evidence, so the preview
reports those failed reads and blocks the steps that need them. Read
`preview.diagnostics()` before you use the steps to make a decision.

## Review an AS3 tenant

`Device.as3Workload` drafts one tenant from ADC JSON without contacting the
device. Give the tenant an explicit workload owner. AS3 owns the whole tenant
partition and can delete objects omitted from the declaration.

```kotlin
device.as3Workload(declaration, tenant = "Shop", owner = "payments").use { draft ->
    draft.compare()
    val proposal = draft.preview()
    // Review the planned changes and blockers before qualification or submission.
}
```

`compare()` suspends the caller while AS3 compares the declaration and the SDK
loads the baseline. The account needs write permission because AS3 can create
temporary objects and record the comparison.

## Run both fixtures

Use JDK 21 or newer, `kotlinc`, `jq`, and the matching Java and Kotlin SDK JARs and
JNI library. Set `SDK` to the directory that holds the SDK files and `COROUTINES`
to `kotlinx-coroutines-core-jvm.jar` from your Kotlin installation. Run these commands
from the repository root or the root of the Kotlin manual download.

Use [BigipRollout.kt](../examples/application/BigipRollout.kt) for the offline plan
and [BigipEstateReaders.kt](../examples/estate/BigipEstateReaders.kt) for the preview.
The second example reads [checkout.scf](../../../fixtures/estate/checkout.scf) and
the `manifest` from [checkout-rehearsal.json](../../../fixtures/estate/checkout-rehearsal.json).
Neither fixture connects to a device.

```bash
cp="$SDK/bigip-control-0.1.0.jar:$SDK/bigip-control-0.1.0-kotlin.jar:$COROUTINES"
kotlinc -jvm-target 21 -include-runtime -cp "$cp" -d estate-examples.jar \
  bindings/kotlin/examples/application/BigipRollout.kt \
  bindings/kotlin/examples/estate/BigipEstateReaders.kt
java --enable-native-access=ALL-UNNAMED -Djava.library.path="$SDK" \
  -cp "$cp:estate-examples.jar" BigipRolloutKt fixtures/estate/checkout-two-site-release.json
jq '.manifest' fixtures/estate/checkout-rehearsal.json > checkout-manifest.json
java --enable-native-access=ALL-UNNAMED -Djava.library.path="$SDK" \
  -cp "$cp:estate-examples.jar" BigipEstateReadersKt checkout-manifest.json fixtures/estate/checkout.scf
```
